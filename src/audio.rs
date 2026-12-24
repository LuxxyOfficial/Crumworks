//! Plays the mixer through the classic Windows waveOut API, on its own thread.
//! The device is only open while there is something to hear.

use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::synth::{Effect, Mixer, RATE};

/// Four buffers of 23 ms each: quick to respond without stuttering.
const BUFFERS: usize = 4;
const BUFFER_SAMPLES: usize = 512;

pub enum Command {
    Play(Effect),
    Music(bool),
}

pub fn start() -> Sender<Command> {
    let (sender, receiver) = channel();
    // If the thread can't start, the game just stays silent.
    let _ = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || run(receiver));
    sender
}

fn apply(mixer: &mut Mixer, command: Command) {
    match command {
        Command::Play(effect) => mixer.play(effect),
        Command::Music(on) => mixer.set_music(on),
    }
}

fn run(commands: Receiver<Command>) {
    let mut mixer = Mixer::new();
    // Sleep here, using no CPU, until there is something to play.
    while let Ok(command) = commands.recv() {
        apply(&mut mixer, command);
        if !mixer.idle() && !unsafe { stream(&mut mixer, &commands) } {
            // No usable sound device. Forget this sound and try next time.
            mixer = Mixer::new();
        }
    }
}

/// Open the device and feed it until the mixer runs dry. Returns false if the
/// device couldn't be used.
///
/// # Safety
/// Calls waveOut. The buffers and headers outlive the device: it is reset and
/// closed before they are dropped.
unsafe fn stream(mixer: &mut Mixer, commands: &Receiver<Command>) -> bool {
    let event = CreateEventW(null(), 0, 0, null());
    if event.is_null() {
        return false;
    }
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut device: HWAVEOUT = null_mut();
    if waveOutOpen(
        &mut device,
        WAVE_MAPPER,
        &format,
        event as usize,
        0,
        CALLBACK_EVENT,
    ) != 0
    {
        CloseHandle(event);
        return false;
    }

    let mut data = [[0i16; BUFFER_SAMPLES]; BUFFERS];
    let mut headers: [WAVEHDR; BUFFERS] = std::mem::zeroed();
    let size = std::mem::size_of::<WAVEHDR>() as u32;
    for (header, buffer) in headers.iter_mut().zip(&mut data) {
        header.lpData = buffer.as_mut_ptr().cast();
        header.dwBufferLength = (BUFFER_SAMPLES * 2) as u32;
        waveOutPrepareHeader(device, header, size);
        header.dwFlags |= WHDR_DONE;
    }

    let mut working = true;
    while working {
        loop {
            match commands.try_recv() {
                Ok(command) => apply(mixer, command),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    mixer.set_music(false);
                    break;
                }
            }
        }
        let mut playing = 0;
        for header in &mut headers {
            // The driver sets this flag from another thread.
            // The header is a packed struct, hence the unaligned read.
            let flags = std::ptr::addr_of!(header.dwFlags).read_unaligned();
            if flags & WHDR_DONE == 0 {
                playing += 1;
            } else if !mixer.idle() {
                let buffer = std::slice::from_raw_parts_mut(header.lpData.cast(), BUFFER_SAMPLES);
                mixer.fill(buffer);
                header.dwFlags &= !WHDR_DONE;
                working &= waveOutWrite(device, header, size) == 0;
                playing += 1;
            }
        }
        if playing == 0 {
            break;
        }
        // Stop if the device goes quiet for too long, e.g. it was unplugged.
        working &= WaitForSingleObject(event, 1_000) == 0;
    }

    waveOutReset(device);
    for header in &mut headers {
        waveOutUnprepareHeader(device, header, size);
    }
    waveOutClose(device);
    CloseHandle(event);
    working
}

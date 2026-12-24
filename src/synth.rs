//! Every sound is worked out from scratch, so there are no audio files to
//! load. No Windows code here, so it can be tested anywhere.

pub const RATE: u32 = 22_050;
/// Most sounds that can overlap before the oldest is dropped.
const MAX_VOICES: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    Click,
    Buy,
    Upgrade,
    SecondBake,
}

#[derive(Clone, Copy)]
struct Voice {
    /// Samples still to wait before starting.
    delay: u32,
    age: u32,
    length: u32,
    phase: f32,
    freq: f32,
    /// Frequency is multiplied by this every sample, to slide the pitch.
    slide: f32,
    volume: f32,
    /// How much of the sound is noise rather than tone.
    noise: f32,
    music: bool,
}

fn samples(seconds: f32) -> u32 {
    (seconds * RATE as f32) as u32
}

fn voice(at: f32, seconds: f32, freq: f32, volume: f32) -> Voice {
    Voice {
        delay: samples(at),
        age: 0,
        length: samples(seconds),
        phase: 0.0,
        freq,
        slide: 1.0,
        volume,
        noise: 0.0,
        music: false,
    }
}

/// Frequency of a MIDI note number (69 is the A above middle C).
fn pitch(note: u8) -> f32 {
    440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0)
}

/// Eight bars of our own tune, one row per bar: a bass note, then eight
/// melody notes (0 is a rest).
const TUNE: [(u8, [u8; 8]); 8] = [
    (48, [72, 0, 76, 79, 0, 76, 74, 0]),
    (45, [72, 0, 69, 72, 0, 76, 0, 0]),
    (41, [69, 0, 72, 77, 0, 76, 72, 0]),
    (43, [74, 0, 71, 74, 79, 0, 0, 0]),
    (48, [76, 0, 79, 84, 0, 79, 76, 0]),
    (40, [79, 0, 76, 71, 0, 74, 0, 0]),
    (41, [77, 0, 76, 72, 0, 69, 72, 0]),
    (43, [74, 76, 74, 71, 67, 0, 0, 0]),
];
const STEP_SECONDS: f32 = 0.3;

pub struct Mixer {
    voices: Vec<Voice>,
    music: bool,
    step: usize,
    until_step: u32,
    random: u32,
}

impl Mixer {
    pub fn new() -> Mixer {
        Mixer {
            voices: Vec::with_capacity(MAX_VOICES),
            music: false,
            step: 0,
            until_step: 0,
            random: 0x2545_f491,
        }
    }

    pub fn set_music(&mut self, on: bool) {
        self.music = on;
        if !on {
            self.voices.retain(|v| !v.music);
            self.step = 0;
            self.until_step = 0;
        }
    }

    /// True when there is nothing to play, so the audio device can be closed.
    pub fn idle(&self) -> bool {
        !self.music && self.voices.is_empty()
    }

    fn add(&mut self, voice: Voice) {
        if self.voices.len() == MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(voice);
    }

    pub fn play(&mut self, effect: Effect) {
        match effect {
            Effect::Click => {
                // A crunch: a short burst of noise over a falling thump.
                let wobble = 0.9 + 0.2 * (self.noise() * 0.5 + 0.5);
                self.add(Voice {
                    noise: 1.0,
                    ..voice(0.0, 0.05, 0.0, 0.22)
                });
                self.add(Voice {
                    slide: 0.9992,
                    ..voice(0.0, 0.09, 320.0 * wobble, 0.3)
                });
            }
            Effect::Buy => {
                self.add(voice(0.0, 0.12, pitch(76), 0.22));
                self.add(voice(0.07, 0.18, pitch(83), 0.22));
            }
            Effect::Upgrade => {
                for (i, note) in [72, 76, 79, 84].into_iter().enumerate() {
                    self.add(voice(0.06 * i as f32, 0.2, pitch(note), 0.2));
                }
            }
            Effect::SecondBake => {
                for (i, note) in [60, 67, 72, 76, 79, 84].into_iter().enumerate() {
                    self.add(voice(0.11 * i as f32, 0.7, pitch(note), 0.18));
                }
            }
        }
    }

    /// White noise between -1 and 1 (xorshift).
    fn noise(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn next_music_step(&mut self) {
        let (bass, melody) = TUNE[self.step / 8];
        let note = melody[self.step % 8];
        if self.step % 4 == 0 {
            self.add(Voice {
                music: true,
                ..voice(0.0, 1.1, pitch(bass), 0.11)
            });
        }
        if note != 0 {
            self.add(Voice {
                music: true,
                ..voice(0.0, 0.5, pitch(note), 0.07)
            });
        }
        self.step = (self.step + 1) % (TUNE.len() * 8);
        self.until_step = samples(STEP_SECONDS);
    }

    pub fn fill(&mut self, out: &mut [i16]) {
        for sample in out {
            if self.music {
                if self.until_step == 0 {
                    self.next_music_step();
                }
                self.until_step -= 1;
            }
            let noise = self.noise();
            let mut mix = 0.0;
            for v in &mut self.voices {
                if v.delay > 0 {
                    v.delay -= 1;
                    continue;
                }
                v.phase = (v.phase + v.freq / RATE as f32).fract();
                v.freq *= v.slide;
                // A triangle wave is soft and very cheap.
                let tone = 4.0 * (v.phase - 0.5).abs() - 1.0;
                let left = 1.0 - v.age as f32 / v.length as f32;
                // A few milliseconds of fade in stops clicks and pops.
                let fade_in = (v.age as f32 / 80.0).min(1.0);
                mix +=
                    (tone * (1.0 - v.noise) + noise * v.noise) * v.volume * fade_in * left * left;
                v.age += 1;
            }
            self.voices.retain(|v| v.age < v.length);
            *sample = (mix.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mixer: &mut Mixer, seconds: f32) -> Vec<i16> {
        let mut out = vec![0; samples(seconds) as usize];
        mixer.fill(&mut out);
        out
    }

    #[test]
    fn effects_play_then_finish() {
        for effect in [
            Effect::Click,
            Effect::Buy,
            Effect::Upgrade,
            Effect::SecondBake,
        ] {
            let mut m = Mixer::new();
            m.play(effect);
            assert!(
                run(&mut m, 0.1).iter().any(|s| *s != 0),
                "{effect:?} is silent"
            );
            run(&mut m, 2.0);
            assert!(m.idle(), "{effect:?} never ends");
        }
    }

    #[test]
    fn music_loops_until_switched_off() {
        let mut m = Mixer::new();
        m.set_music(true);
        run(&mut m, STEP_SECONDS * 70.0);
        assert!(!m.idle());
        assert!(run(&mut m, 2.5).iter().any(|s| *s != 0));
        m.set_music(false);
        assert!(m.idle());
    }

    #[test]
    fn frantic_clicking_stays_bounded() {
        let mut m = Mixer::new();
        for _ in 0..1_000 {
            m.play(Effect::Click);
        }
        assert_eq!(m.voices.len(), MAX_VOICES);
    }

    /// Writes a sample of every sound, to listen to without the game:
    /// `cargo test preview -- --ignored`
    #[test]
    #[ignore]
    fn preview() {
        let mut m = Mixer::new();
        let mut all = Vec::new();
        for effect in [
            Effect::Click,
            Effect::Click,
            Effect::Buy,
            Effect::Upgrade,
            Effect::SecondBake,
        ] {
            m.play(effect);
            all.extend(run(
                &mut m,
                if effect == Effect::SecondBake {
                    1.8
                } else {
                    0.7
                },
            ));
        }
        m.set_music(true);
        all.extend(run(&mut m, STEP_SECONDS * 64.0));
        let size = all.len() as u32 * 2;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + size).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(RATE.to_le_bytes());
        wav.extend((RATE * 2).to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend(size.to_le_bytes());
        wav.extend(all.iter().flat_map(|s| s.to_le_bytes()));
        std::fs::write("target/sound-preview.wav", wav).unwrap();
    }
}

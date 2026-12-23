# Crumworks

An ultra lightweight, super optimised cookie clicker game for Windows, written in Rust.

Click the cog cookie, hire bakers, double their output, and leave it running while your PC gets on with real work.

## Why it's small

- One native `.exe`, drawn with plain Windows GDI
- No browser, no Electron, no game engine
- Redraws once a second while baking, and when you click
- One dependency: `windows-sys` (the Windows API bindings)

Memory target: **under 50 MB**. Every build launches the game on Windows, measures it, and fails if it goes over.

## Play

Download `crumworks.exe` from [Releases](../../releases) and run it. Windows may warn you because the file isn't signed.

| Action | How |
| --- | --- |
| Bake | Click the cookie |
| Hire a baker | Click its row |
| Double a baker | Click the ×2 button beside it |
| Double your clicks | Buy Floury Fingers |
| Second bake | Restart for starter, a permanent +10% each |
| Buy a perk | Spend starter on it (the +10% stays) |
| Export | Click Export save |
| Import | Drag a save file onto the window |

Progress saves every 30 seconds and when you close the game, to `%APPDATA%\Crumworks\save.txt`. Exports go to your Documents folder.

## While you're away

Your bakers keep working when the game is closed or your PC is asleep, at 50% speed (75% with Night Shift), for up to 30 days. This is worked out from the time stored in the save, so it applies to imported saves too.

## Build it yourself

Install [Rust](https://rustup.rs), then:

```
cargo run --release
```

`cargo test` checks the game rules, which live in `src/game.rs`. The window is in `src/window.rs`.

## Licence

[MIT](LICENSE)

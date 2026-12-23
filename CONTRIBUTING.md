# Contributing

Bug reports, fixes and new modes are welcome.

## Report a bug

Open an issue with:

- your keyboard model and its USB ID (Device Manager > the keyboard > Details > Hardware Ids)
- your Windows version and the app version
- what the lights did, and what you expected
- the text at the top of the app's window
- whether the RK Keyboard app was running, and whether its Music mode was on

## Change the code

1. Fork the repository and make a branch.
2. Make one change per pull request.
3. Run `cargo test` and `cargo build --release`.
4. If the change affects the lights, try it on a real keyboard and say so in the pull request. If you could not, say that too.

The README lists what each source file does and how to add a mode.

## Things to keep

- Keep the 2 ms pause between USB packets. The keyboard freezes without it.
- Keep `src/pace.rs` in charge of sending. Lights sent while typing can cause missed or repeating keys.
- Never store or send key presses, screen contents or messages.
- Use the `windows` crate already in the project before adding another dependency.

## Other keyboards

The USB ID and packet format are in `src/keyboard.rs`; key positions are in `src/layout.rs`. Do not add a USB ID you
have not tested: another model may expect different packets.

By contributing, you agree that your work is released under the MIT License.

# Contributing

Bug reports, translations and small fixes are welcome, in English or Chinese. For anything bigger, please open an issue first, so that nobody works in vain.

## Before you send a change

```sh
cargo test
cargo clippy
```

Changes to the interface also need the screen checks, see [bench/README.md](bench/README.md).

## Good to know

- Texts of the interface are written in Chinese in the code, and `src/i18n/en.rs` holds the English ones. `cargo test` reports a missing or unused one.
- Rusel should stay small. Please explain why a new dependency is needed, and run `python3 bench/notices.py` afterwards.
- Claude Code stays as Anthropic publishes it. Rusel doesn't modify it, read its sign-in or work around its limits.
- Don't put real names, keys or conversations into tests and pictures.

## Licence

By sending a change you agree that it is released under this repository's [licence](LICENSE): Apache-2.0 with the Commons Clause. You keep the copyright of your part.

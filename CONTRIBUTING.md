# Contributing to Hive

Thanks for helping improve Hive.

## Issues

Open an issue on [GitHub](https://github.com/xhusnain/hive/issues) for bugs and ideas. For a bug, include your OS, how you installed Hive and the steps to reproduce it.

## Pull requests

1. Fork the repo and create a branch from `main`.
2. Build and run Hive:
   ```bash
   cargo build -p hive --bin hive --features gui
   ./target/debug/hive
   ```
3. Run the tests for what you changed, for example `cargo test -p hive --lib -- settings_view`.
4. Format the files you changed with `rustfmt --edition 2024 <file>`.
5. Open a pull request that says what changed and how you tested it. Add a screenshot for UI changes.

## License

By contributing you agree that your work is licensed under the same licenses as Hive: AGPL-3.0, and MIT for the `hiveui_core` and `hiveui` crates.

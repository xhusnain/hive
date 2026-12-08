# Frequently Asked Questions

### How do I install Hive?

On macOS run:

```bash
curl -fsSL https://raw.githubusercontent.com/xhusnain/hive/main/install.sh | bash
```

It builds Hive and puts `Hive.app` in `/Applications`.

### How do I build it from source?

```bash
cargo build -p hive --bin hive --features gui
./target/debug/hive
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for tests and pull requests.

### Do I need an account or a cloud service?

No. Hive works without signing in. Update checks go to GitHub.

### How do I get updates?

Open Settings > Updates to see what is new and install the latest version.

### What licence is Hive under?

The app is under [AGPL-3.0](LICENSE-AGPL). The UI crates `hiveui_core` and `hiveui` are under [MIT](LICENSE-MIT).

### Where do I get help?

Open an issue on [GitHub](https://github.com/xhusnain/hive/issues).

### How do I report a security problem?

Please don't open a public issue. Open a private [security advisory](https://github.com/xhusnain/hive/security/advisories/new) instead.

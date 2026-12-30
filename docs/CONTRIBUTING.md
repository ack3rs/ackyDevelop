# Contributing to ackyDevelop

Set up a checkout using the [README](../README.md). Before submitting a pull request, run:

```sh
make check
```

This runs Clippy, checks formatting and runs the tests. With [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) installed (`brew install cargo-deny`), it also runs `make audit`: known vulnerabilities (RustSec), licences GPLv3 can take, and where crates come from, as `deny.toml` sets out. For a UI change, also launch the app with `make run` and exercise the affected flow on your platform. Include the checks you ran in the pull request.

## Filing a bug

Use the [bug report template](https://github.com/ack3rs/ackyDevelop/issues/new?template=bug_report.md). Include the app version or commit, OS and architecture, steps to reproduce, and the expected and observed behaviour. Use a small sample project with invented data if possible. Remove credentials, private paths and personal information from logs and screenshots.

Use the [security policy](SECURITY.md) for vulnerabilities.

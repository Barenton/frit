# Contributing

Bug reports and pull requests are welcome. For anything larger than a fix,
open an issue first so the design can be agreed before the work is done. Frit
is meant to stay small, and [moving from Zap](docs/migrating-from-zap.md)
lists some things it leaves out on purpose.

## Building and testing

The compiler is a Rust crate and needs Rust 1.85 or later. The Luau tools are
pinned in `rokit.toml`: run `rokit install` once.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
sh tests/typecheck.sh
sh tests/headless.sh
stylua --check runtime tests/fixtures tests/studio tests/headless
selene runtime tests/fixtures tests/studio tests/headless
```

CI runs the same checks. [tests/README.md](tests/README.md) describes each
suite, including the one that runs in Roblox Studio, which CI cannot run. Say
in the pull request whether you ran it when a change touches `runtime/`.

## What a change needs

- The [specification](docs/README.md) is what the code follows. A change in
  behavior changes the specification in the same pull request.
- The generated output of the `game` and `edge` fixtures is committed.
  Rebuild it with `frit build` in each fixture after changing the generator
  or `runtime/`, and never edit it by hand.
- A change to the wire format or to what a schema means follows
  [versions and compatibility](docs/versioning.md).
- Tests cover the failure paths as well as the successful output.

## Commits and pull requests

- One logical change per pull request.
- Commit subjects are imperative and capitalized, with no trailing period, in
  about 60 characters: `Reject import cycles in the resolver`.
- The description says what changed, why, and how it was checked.

A pull request is merged once its checks pass on the current `main`.

By contributing you agree that your work is released under the
[MIT license](LICENSE).

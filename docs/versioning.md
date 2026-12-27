# Versions and compatibility

This is the policy Frit's releases follow. The first one is `v0.1.0`, and the
[changelog](../CHANGELOG.md) says what each one changed.

## What has a version

| Version | Where it is | Changes when |
| --- | --- | --- |
| Compiler | `frit --version`, and `compiler` in the manifest | Every release. |
| Wire version | `wire_version` in the manifest, and the Hello a client sends first | The byte layout of packets, frames or any type changes. |
| Fingerprint | `fingerprint` in the manifest | The schema, the wire version or a compiled limit changes in a way the other side has to know. |
| Lockfile version | `version` in `frit.lock` | The lockfile's format changes. |
| Manifest version | `version` in the manifest | The meaning of an existing key changes. |

## Server and client

A server and its clients have to be built from the same schema by the same
compiler. Roblox ships both sides of a place together, so this holds without
any effort as long as the generated modules of both sides come from one
build.

The [handshake](spec/runtime.md#handshake) checks the part that decides how a
message is encoded: the wire version and the fingerprint. What does not change
that, such as an event's rate or the server's budgets, is not in either. A
client whose fingerprint differs is refused with `ProtocolMismatch` before it can send or
receive a message, and nothing is kicked. Frit does not try to let an old
client talk to a new server. [`frit diff`](spec/project.md#comparing-builds)
shows what changed between two builds, with what changes the fingerprint apart
from what does not.

Renaming a field, an argument or a variant changes the fingerprint, although
the bytes on the wire stay the same. [Protocol identity](spec/identity.md)
says what the fingerprint covers and why.

## Between releases

Before 1.0, the number that goes up says what to expect:

- The middle number, as from `v0.1.0` to `v0.2.0`, for a new feature or for
  anything that can break a project. That includes a fix that refuses a
  schema, a `frit.toml` or a call that worked before, and one that changes the
  fingerprint of a schema. The schema language, the wire format, the generated
  API and the file formats can all change.
- The last number, as from `v0.2.0` to `v0.2.1`, for fixes alone. Schemas,
  `frit.toml` and the code that uses the generated modules keep working, and
  no fingerprint changes. The output may differ, so rebuild after upgrading.

The release notes say what changed and what a project has to do. A newer
compiler reads an older lockfile, so message IDs survive an upgrade.

From 1.0:

- A patch release does not change what a schema generates, apart from fixes
  to generated code that was wrong.
- A minor release accepts every schema and `frit.toml` the previous one did,
  and keeps the generated API source compatible. Its output may differ, so
  rebuild after upgrading. It can add to the schema language.
- A major release can break any of this, with a migration note for each
  change.

The schema language is at version 1 and the wire format at version 2, which
added runs of a fixed-size message. Both can still change before 1.0. A new
wire version changes every fingerprint, so both sides of a game move to it in
the same build.

## Pinning the compiler

Pin the compiler in the project's tool manager, so that every developer and
CI build with the same one. Frit never downloads or updates itself, and the
generated modules need nothing installed at runtime: the runtime they use is
generated with them.

Each generated module says it was generated, and the manifest records the
compiler version that wrote it. `frit verify` fails when the committed output
is not what the installed compiler would write, which is also how a compiler
upgrade that was not followed by a rebuild shows up in CI.

## Releases

A release is a tag on `main`. The release workflow builds the compiler for
Linux and macOS on x86-64 and ARM and for Windows on x86-64. It attaches the
archives and a `SHA256SUMS` file to a draft release, which a maintainer
publishes. A release is named after its tag, `v0.1.0`.

Before publishing, the maintainer attaches the benchmark reports measured at
the tagged commit, packaged as
[Release evidence](../bench/README.md#release-evidence) says, and adds the
line `package.py` prints to `SHA256SUMS`. The release notes give the
verdict the archive records, and say where the sessions ran: in Studio or on
a live server.

A published release does not change. Its tag stays on its commit, and its
archives and checksums are not replaced, so a version that a project pins
always names the same compiler. A mistake in a release is fixed by the next
version.

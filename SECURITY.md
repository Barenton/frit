# Security

## Reporting a vulnerability

Report it privately through
[GitHub's vulnerability reporting](https://github.com/Barenton/frit/security/advisories/new),
not in a public issue. Say what an attacker can do, which version you used,
and include a schema or packet that shows it if you can. You should hear back
within a week.

## What counts

The [threat model](docs/spec/threat-model.md) says what Frit defends against
and what it leaves to the game. A way for a client to get past those
defenses is a vulnerability: a packet that crashes the server's decoder, runs
a listener with values the schema forbids, or costs the server more than its
budgets allow, for example. So is generated code that differs from what the
compiler was given.

Whether a player is allowed to do what a valid message asks is the game's
check, not Frit's.

## Supported versions

Fixes go into the latest release. A published release is never changed, so a
fix is always a new version.

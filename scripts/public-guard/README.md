# public-guard

Keeps internal material (secrets, machine paths, internal task keys, private notes) out of this public repository.

- Local hooks: `git config core.hooksPath scripts/public-guard/hooks`
- Optional private patterns: `git config publicguard.denylist /absolute/path/to/denylist.txt`
  (one plain-text pattern per line, case-insensitive) and `git config publicguard.authors you@example.com`.
- CI runs the same checks on every push and pull request (`.github/workflows/public-guard.yml`),
  reading private patterns from the `PUBLIC_GUARD_DENYLIST` secret and allowed authors from the
  `PUBLIC_GUARD_AUTHORS` repository variable.

The CI job fails closed when `PUBLIC_GUARD_AUTHORS` is not set. Private patterns (names, handles, personal
addresses) can only be checked where the denylist is available — the maintainer's local hooks and the CI
secret — so keep the local hooks installed.

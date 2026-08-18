# This fork

Herdr with local changes to the `terminal attach` client. Upstream is
`herdrdev/herdr`; this fork exists because one of the changes is a feature in
territory the maintainer has marked opinionated, so it is ours to carry.

## Branches

| branch | what it is |
| --- | --- |
| `lapin-v0.8.0` | integration branch. This is what the flake pins and what nix builds. |
| `fix-attach-mouse-capture` | upstream candidate: `ui.mouse_capture` never reached the attach path. |
| `fix-attach-wheel-arrows` | upstream candidate: the wheel typed cursor keys into the pane. |
| `attach-wheel-scroll` | fork-only feature: `ui.attach_wheel_scroll`. |

The three change branches are a stack, each off the one above it, because they
genuinely depend on each other: the second bug is only reachable once the first
is fixed, and the feature replaces the second fix's behaviour with a better one
behind a flag. `lapin-v0.8.0` is the tip plus this file.

## Which of these can go upstream

Read `CONTRIBUTING.md` first; it is stricter than most.

The two `fix-` branches are reproducible bugs, small, and touch no config
surface, so they fit the automated `fix:` title and churn budget for
non-maintainer PRs. Either can be opened as a PR on its own.

`attach-wheel-scroll` cannot. It adds a config option and changes mouse
behaviour, and CONTRIBUTING names mouse ergonomics as part of herdr's
deliberate direction: that route starts with a GitHub Discussion, not a PR. It
also blows the churn budget. Assume we carry it.

## Rebasing onto a new upstream release

```sh
git fetch upstream --tags
git rebase --onto vX.Y.Z v0.8.0 attach-wheel-scroll   # and the two fix branches
git switch -c lapin-vX.Y.Z attach-wheel-scroll
```

Then point `herdr.url` in `personal-ai/flake.nix` at the new integration branch
and `nix flake update herdr`.

The attach client is the only thing touched, in four files:
`src/client/mod.rs` carries all the behaviour; `src/config/model.rs` adds the
option; `src/input/model.rs` and `src/raw_input.rs` only widen two `#[cfg]`
attributes so the client can reach `TerminalKey::vt_bytes` and
`parse_raw_input_bytes_with_ranges` outside tests. Those two are the most
likely to conflict and the least interesting to resolve.

## Verifying a rebuild

Unit tests: `cargo test --release --bins`. Expect roughly 2905 passed / 64
failed; the failures are environment-dependent (`config::io` tests assume
writable temp paths and poison a shared lock, cascading into everything that
takes it) and are present on pristine upstream too. Compare against a pristine
tag build before believing a new failure is ours.

Behaviour, which the unit tests cannot cover, needs a real pty. Attach to a
scratch pane with `script -qc "stty rows 40 cols 120; herdr terminal attach
<term>" out.bin` and drive it from a pipe. Two assertions matter: bare `ESC[A`
must not reach a pane running `cat -v`, and a Kitty-encoded `ESC[1;1:1A` must
arrive there as `ESC[A`. Note the client takes several seconds to attach when
another client is being taken over, so input written immediately arrives
buffered at startup rather than spread out.

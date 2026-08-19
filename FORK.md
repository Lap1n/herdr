# This fork

Herdr with local changes to the `terminal attach` client. Upstream is
`herdrdev/herdr`; this fork exists because one of the changes is a feature
upstream has shown no appetite for, so it is ours to carry.

## Branches

| branch | what it is |
| --- | --- |
| `lapin-v0.8.0` | integration branch. This is what the flake pins and what nix builds. |
| `fix-attach-mouse-capture` | upstream candidate: `ui.mouse_capture` never reached the attach path. |
| `fix-attach-wheel-arrows` | upstream candidate: the wheel typed cursor keys into the pane. |

`lapin-v0.8.0` is a linear stack of five commits off the `v0.8.0` tag: the two
fixes, the stream feature, its skew fallback, and this file. The two `fix-`
branches point at the first and second of those commits exactly, so either can
be opened as a PR without further work, and the second is off the first because
the bug it fixes is only reachable once the first is fixed.

A linear integration branch is the whole trick to keeping the rebase cheap:
there is no merge to redo and no per-feature branch to shepherd, so moving to a
new release is one `git rebase --onto`.

### The retired branches

`attach-stream` carries the working history of the stream feature, which the
integration branch has as one squashed commit (`cc9bd15e`). It is left on
`origin` as provenance and is not maintained; it still sits on the old
`attach-wheel-scroll` base and should not be merged or rebased.

`attach-wheel-scroll` (`ui.attach_wheel_scroll`) was a fork-only feature that
made the wheel scroll the pane's viewport without capturing the mouse. Stream
mode obsoleted it: the host terminal owns scrolling now, so the option was inert
whenever `attach_stream` was on. It was 426 insertions across the client input
loop -- half the fork and by far the most conflict-prone part of it, since the
input loop is what upstream churns most.

It was dropped rather than kept, and the deciding measurement was that upstream
`v0.8.0` plus `attach_stream` alone reproduces stream mode exactly: 842 bytes,
no alternate screen, zero CUP repaints, replay and live output both present --
indistinguishable from the same test with all four changes applied.

The branch still exists at `origin/attach-wheel-scroll` if the frame transport
ever needs it back. Do not merge it without a reason: the whole point of
dropping it was the rebase cost.

## Which of these can go upstream

**None of it can go upstream as a pull request.** `CONTRIBUTING.md` reads as
though a focused non-maintainer `fix:` PR is acceptable, and that reading is
wrong. The enforced policy is `.github/APPROVED_CONTRIBUTORS`: a gate bot closes
any implementation PR from anyone not on that list, within seconds, regardless
of size or quality. Both fix branches were opened as PRs (#2990, #2991) and shut
in under a minute. Do not spend the effort again.

The sanctioned route for a bug is an issue on the bug template, and the policy
is explicit that a report neither reserves the work nor authorises a patch:
accepted fixes are implemented by the maintainer's own agents. Both fixes are
filed that way and are open:

| issue | branch it corresponds to |
| --- | --- |
| [#2992](https://github.com/herdrdev/herdr/issues/2992) | `fix-attach-mouse-capture` |
| [#2993](https://github.com/herdrdev/herdr/issues/2993) | `fix-attach-wheel-arrows` |

If either is fixed upstream, drop the corresponding commit from the stack on the
next rebase rather than resolving a conflict against their version of it.

`attach-stream` is further out still. It adds a config option and a protocol
variant, which needs a Discussion rather than an issue, and upstream #1393 was
closed without addressing the underlying "no scrollback in an attach window"
complaint, so there is no visible appetite. Assume we carry it indefinitely.

## Rebasing onto a new upstream release

```sh
git fetch upstream --tags
git switch -c lapin-vX.Y.Z lapin-v0.8.0
git rebase --onto vX.Y.Z v0.8.0 lapin-vX.Y.Z

# then re-point the two PR branches at the rebased fixes
git branch -f fix-attach-mouse-capture lapin-vX.Y.Z~4
git branch -f fix-attach-wheel-arrows  lapin-vX.Y.Z~3
```

Then `nix flake update herdr` in `personal-ai`; `flake.nix` pins the integration
branch by name, so a new one needs the URL updated too.

Where the conflicts will be. The two fixes touch only `src/client/mod.rs`.
`attach-stream` is wider but mostly additive: `src/server/stream_sinks.rs` is a
new file nothing upstream can conflict with, and the server changes are
insertions at known points. The three that need care are the tee in
`src/pane.rs` (which must land in *both* pane constructors -- see below), the
`ClientLaunchMode` variant in `src/protocol/wire.rs`, and the `TerminalGuard`
fields in `src/client/mod.rs`.

## Verifying a rebuild

Unit tests: `cargo test --release --bins`. Expect roughly 2898 passed / 64
failed; the failures are environment-dependent (`config::io` tests assume
writable temp paths and poison a shared lock, cascading into everything that
takes it) and are present on pristine upstream too. Compare against a pristine
tag build before believing a new failure is ours.

Behaviour needs a real pty, and stream mode has one trap worth knowing. There
are **two** pane constructors in `src/pane.rs`, each with its own pty read
callback, and the headless server uses the second one. Tee only the first and
the feature still looks like it works: the attach replays scrollback on connect,
so bytes arrive and read like live output, then nothing ever follows. Any test
must therefore assert on output produced *after* the client attached.

A run that catches it:

```sh
export HERDR_SOCKET_PATH=/tmp/hs-test.sock          # never the live server
herdr server &
# create a pane, echo a marker into it, then attach and echo a second marker
script -qfc "stty rows 40 cols 120; herdr terminal attach <term> --takeover" out.bin
```

Assert four things: the pre-attach marker is present (replay), the post-attach
marker is present (the tee), `ESC[?1049h` is absent (no alternate screen), and
there are no `ESC[<row>;<col>H` sequences (no rendered repaints). A frame-mode
run of the same test gives roughly 91 KB with the alternate screen and several
thousand CUP repaints; stream mode gives under a kilobyte with neither.

Two harness traps, both of which produce convincing false failures. `script`
buffers about 88 KiB and discards it on `SIGTERM`, so a small capture reads as
zero bytes -- use `script -f` to flush after every write. And piped stdin
arrives buffered before the client finishes attaching, so a detach key meant for
later fires in milliseconds.

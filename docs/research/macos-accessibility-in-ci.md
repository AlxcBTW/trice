# Accessibility on GitHub-hosted macOS runners

Question: can a hosted `macos-latest` (arm64) runner grant Accessibility (and
Screen Recording) to a test binary, so that Trice's macOS desktop path can be
exercised in CI?

## What the sources say

- The runner image itself writes TCC rows. Its build script
  `configure-tccdb-macos.sh` runs `sudo sqlite3` against
  `/Library/Application Support/com.apple.TCC/TCC.db` and against the user's
  `~/Library/Application Support/com.apple.TCC/TCC.db`. It grants
  `kTCCServiceAccessibility` to `/bin/bash`, `/usr/bin/osascript`,
  `com.apple.Terminal`, `com.apple.dt.Xcode-Helper` and the runner's own
  provisioner and `hosted-compute-agent`, and screen capture to the agent.
  https://github.com/actions/runner-images/blob/main/images/macos/scripts/build/configure-tccdb-macos.sh
- Older answers say it cannot be done at run time because SIP is on
  (2020 to 2021: runner-images #3286, #1567, #553). Later answers show the
  opposite: inserts into both databases work on `macos-13` for Screen Recording
  (runner-images #7818, discussion #7792) and for Apple Events (#8214, works
  only on `macos-13` per the maintainers), and projects do it today:
  - `crowecawcaw/agent-desktop` inserts `kTCCServiceAccessibility` with
    `client_type=1` for its own test binary, `osascript`, `bash` and `zsh` into
    the system database with `sudo sqlite3`, then runs TextEdit tests on
    `macos-latest`.
    https://github.com/crowecawcaw/agent-desktop/blob/main/.github/workflows/e2e-macos.yml
  - `xa11y/xa11y` ships `scripts/grant_macos_tcc.sh`: named-column
    `INSERT OR REPLACE` into the system database for the resolved binary path
    (`client_type=1`, `auth_value=2`), a busy timeout and retry because `tccd`
    holds the file, a read-back, and `launchctl stop com.apple.tccd`.
    It states that hosted runners allow the write.
    https://github.com/xa11y/xa11y/blob/main/scripts/grant_macos_tcc.sh
  - `wende/macbeth` (2026-07) clones the `/bin/bash` row for its binary in the
    user database only.
    https://github.com/wende/macbeth/commit/7cfc9d6bfba6b220fd2e6de67579529a5c700c30
  - `pokutuna/mcp-chrome-tabs` inserts into both databases on `macos-15`,
    positionally (17 columns), and restarts `tccd`.
- Not all of it works everywhere: in December 2025 a project reported that
  inserts into the user database failed on `macos-14` (runner-images #12616),
  and the `access` table's columns differ between macOS versions, so inserts
  should name their columns.
- On macOS 15 a legacy screen capture raises a recurring "bypass the system
  private window picker" alert unless `replayd`'s approvals file is seeded;
  the image script does that for the runner agent (same script).
- The client is the binary's absolute path (`client_type=1`) or a bundle id
  (`client_type=0`). TCC judges the "responsible process", so a child of the
  runner agent or of `bash` may inherit their rows.

## Consequence for Trice

Accessibility needs no Screen Recording: Trice's macOS look and click use the
Accessibility API only (`see-app` also works on macOS 14 and later, but needs the Screen Recording permission, which the job writes as well; ADR 0021).
The `gesture-macos` job therefore writes a row for the test binary into both
databases, restarts `tccd`, and the tests fail loudly when
`AXIsProcessTrusted` is false. Whether the write is accepted is decided by the
runs of that job; the results are in the pull request.

## What the `gesture-macos` job found

On `macos-latest` (arm64), `sudo sqlite3` wrote the `kTCCServiceAccessibility`
row for the test binary into both the system and the user `TCC.db` without
error, so SIP does not stop the write on the hosted image. The tests then ran
with `AXIsProcessTrusted` true and read, typed into and operated TextEdit.
`sudo launchctl kickstart -k system/com.apple.tccd` answers "Could not find
service" and is harmless; the grant was seen without it. Screen Recording was
not needed and not granted.

Two things about the tests, found the hard way: `NSWorkspace`'s list of
running apps is not refreshed in a process without a run loop, so each test
runs in its own process; and a document changed only through its Accessibility
value is not marked as edited, so closing its window asks nothing.

## Screen Recording for the picture tests

`see-app` on macOS (ADR 0021) uses ScreenCaptureKit's `SCScreenshotManager`
(macOS 14 and later; Apple's documentation lists it as "macOS 14.0+" and
marks `CGWindowListCreateImage` "Deprecated: Please use ScreenCaptureKit
instead"). It needs Screen Recording, so the `gesture-macos` job writes a
`kTCCServiceScreenCapture` row for the test binary next to the Accessibility
row. The results of that are in the pull request that added it.

On `macos-latest` the same `sudo sqlite3` insert for `kTCCServiceScreenCapture`
was accepted in both databases, and `CGPreflightScreenCaptureAccess` then
returned true, so `SCScreenshotManager` took the picture without a prompt. The
runner's display has a backing scale of 1 (a 673 by 439 point window gave a
673 by 439 pixel picture), so the mapping across a scale of 2 is covered by a
unit test in `picture.rs`, not by CI. A test process has no window-server
connection until something asks for one; without it CoreGraphics stops with
`CGS_REQUIRE_INIT`, so `see-app` asks for the main display first.

# Ovrtone Link helper

A small program that joins an Ableton Link session on your network (tempo, beat, phase,
start and stop) and shares it with programs on the same computer over TCP on `127.0.0.1`
port 17000. It never listens on any other interface.

Ovrtone starts it when you switch on Link in the Synchronization menu. It has no window, runs
one copy at a time, and quits about 30 seconds after the last program using it disconnects.

## Protocol

It speaks the protocol of Deep Symmetry's Carabiner, so programs written for Carabiner work with
it and Ovrtone works with Carabiner. One command per line; every command gets one line back.
A `status` line is also sent on connect and whenever the tempo, peers or transport change.
Times are integer microseconds on Link's clock, in the same base as `:start`.

```
status                                  -> status { :peers 1 :bpm 120.000000 :start 734... :beat 597.737570 :playing false }
bpm 128                                 -> status ...            (20 to 999, else bad-bpm)
beat-at-time <us> <quantum>             -> beat-at-time { :when <us> :quantum 4.000000 :beat 5.250000 }
phase-at-time <us> <quantum>            -> phase-at-time { :when <us> :quantum 4.000000 :phase 1.250000 }
time-at-beat <beat> <quantum>           -> time-at-beat { :beat 100.000000 :quantum 4.000000 :when <us> }
request-beat-at-time <beat> <us> <q>    -> status ...
force-beat-at-time <beat> <us> <q>      -> status ...
enable-start-stop-sync                  -> status ... (with :playing)
disable-start-stop-sync                 -> status ... (without :playing)
start-playing <us> / stop-playing <us>  -> status ...
version                                 -> version "0.1.0"
enable-link / disable-link              -> status ...   (not in Carabiner; Link is on at start)
```

`status` reports `:start` and `:beat` against a quantum of 4. Your clock in Link's base at the
moment a `status` was written is `:start + :beat * 60000000 / :bpm`.

Options: `--port <n>` to listen elsewhere.

## Building

Needs Rust, CMake and LLVM (libclang), which the Link bindings use to build Link itself.

```
cargo build --release
```

The program is `target/release/ovrtone-link-helper.exe` (on Windows). Put it next to
`ovrtone.exe` or in `%APPDATA%\ovrtone\link-helper\`.

## Licence

GNU General Public License, version 2 or (at your option) any later version: see `LICENSE`.
This is the licence of Ableton Link and of the `rusty_link` bindings it is built with.

Anyone who gives out this program (as a download or in an installer) must also give out its
complete source code, this folder, under the same licence: publish the source alongside every
download, or with a written offer as the GPL describes.

Ableton and Link are trademarks of Ableton AG. This program is not made or endorsed by Ableton.

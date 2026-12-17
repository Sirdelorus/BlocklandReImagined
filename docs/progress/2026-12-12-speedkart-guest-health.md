# SpeedKart guest Add-On health

A Windows v0.4.8 guest log reported that the downloaded `gamemode_speedkart`
Add-On's `gamemode_speedkart-rules` companion was not installed or enabled
and that its rules therefore did not run. The download cache contained the
SpeedKart assets and the manifest declaration, not the host rules. The
report was based on the guest's package list, so it could not make that
claim about the host. This is separate from the transient catalog's
metadata-only host references for validating downloaded binds.

The remote-join preparation now excludes missing rules-companion diagnostics
for downloaded packages. It does not mark companions enabled or load their
code. Local package and host checks, separate runtime diagnostics, missing
dependencies, and import failures are unchanged. Spectating, duplicate
spawns and the host's particular game configuration are not addressed here.

The focused regression reproduces the observed SpeedKart diagnostic with a
small manifest and a guest-shaped package set before the fix. It checks
that the host still warns, the guest does not infer failure from absence,
and other guest diagnostics are preserved. The package unit suite passed
on Windows. No third-party assets were changed or committed.

Windows validation also type-checked the client and its tests with
`cargo check --offline --locked -p bri-client --tests`. A separate
read-only replay against the cached v0.4.8 manifest produced the exact
original warning with the old checker and none with the guest checker.
The original multiplayer session was not rerun.

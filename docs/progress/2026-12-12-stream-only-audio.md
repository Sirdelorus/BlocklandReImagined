# Speedkart race tracks stream instead of shipping at join

A guest joining a Speedkart server downloaded the gamemode's whole content
component (~54 MB) before the join finished, and 43 MB of that was the 21
race-track music files. The tracks only ever play for a player the rules
ask to hear one; everyone else downloaded them for nothing. A sound
datablock can now say `stream_only` beside its `music`: the file is no part
of the package's identity or download listing, and a player who plays the
track receives it from the host continuously, voice-chat style — playback
starts as soon as enough bytes have arrived to decode a header and a little
of the track, and the rest streams in during playback.

Only flagged datablocks stream. Fanfares, gags, horns, music bricks and the
audio pack's fifteen songs are exactly as they were. The server music add-on
and `support_servermusic.rhai` keep working unchanged: track ids are the
same, and the host's fade and volume settings still apply, because the
streamed bytes go through the same ogg decode path a shipped file does.

## The structural convention

A directory segment named `stream` (any case) is excluded from package
identity (`hash_dir`) and from the join listing (`Listing::of`) on both
sides, so a guest's installed directory — which never holds the streamed
files — re-hashes to the package's advertised identity, and the seal
fallback's re-hash check keeps passing. The host serves the files on demand:

- `bri_package::sync::stream_files(dir)` walks only under `stream`
  directories; code and over-budget files are refused and named as
  problems, never served.
- `PackageShelf` builds the streamed list per offered package (keyed by
  package id) and adds the files to its object map, so the existing chunked
  `Object` requests serve them with size and hash verification.
- `DownloadRequest::StreamManifest { id }` answers with the package's
  streamed `FileEntry` list; an id the server does not offer is refused.
- `stream_file_to(address, pin, package, path, pipe)` connects like any
  download, asks the manifest, fetches the file in `MAX_OBJECT_CHUNK`
  pieces, verifies size and SHA-256, and writes every piece into the
  track's `BytePipe` as it lands — the decoder reads behind the same pipe
  while the download is still open. The bytes never enter the cache: a
  streamed file is no part of any package's identity.

The client maps a sound's merged `package` folder (`<dir>/assets`, as
`kind_providers` names it) to the package id the joined package list uses,
because the manifest is asked by id and the ids are the same on both sides.
A track whose package no list names is not fetched; it fails like any
missing sound.

## Client playback

`PreparedSounds` records, per lower-case profile, a `StreamSpec` (package
folder, file, authored volume) for a `music` + `stream_only` datablock whose
file is not on disk; a streamed track must be an ogg file, and one that is
not fails loudly at pack load ("a streamed track must be an ogg file, not
X") instead of failing mid-play. A track whose file is here — the host, or a
client that kept it — loads as always and plays from disk.

A rule's request for a streamed track opens its feed (`music_play` →
`open_stream`): `ClientAudio::begin_stream` starts a `Pump` — a std thread
that owns an ogg decoder reading a `BytePipe` the network feeder writes into
as chunks land — holds the track as a live pack sound at its authored
volume, and keeps the request waiting until the pump has probed the header.
`drain_stream_music` polls every open feed each tick: a header that arrived
starts the waiting request, a feed that failed evicts its track (the next
request fetches it fresh), and a feeder task that ended leaves the map.
Several feeds can be open at once; leaving the session aborts them all and
ends every pump, so a track never arrives into the next session.

The pump decodes into a bounded PCM ring the mixer drains without ever
blocking: while the ring starves but the pump runs, the voice stalls —
silence with the cursor held — instead of ending, so a network stutter rides
out like a voice-chat dropout. When the stream completes, the feeder
verifies size and SHA-256 and closes the pipe; mid-stream corruption fails
the decode, culls the voice, and evicts the track so the next request
refetches. Looping lives in the pump (it re-reads the bytes it received); a
replay of a track that already played rewinds the pump before the voice
starts, so the second run begins from the top. Re-enabling music after it
was muted adopts the running pump as a new generation rather than restarting
the download.

Speedkart's 21 tracks moved to
`gamemode_speedkart/content/assets/stream/sounds/music/` (nested under a
`sounds` folder for consistency with the pack's other sounds), their defs
point there and say `"stream_only": true`. The distribution zip still carries the files
(the install limit and walker are unchanged), so a host that installs the
pack holds them and can serve them; a guest's join listing leaves them out.
The join download for the gamemode's content component drops from ~54 MB
to ~11 MB.

## Evidence

- `cargo test -p bri-audio`: 49 lib tests passed, including the new
  `live` tests — the pipe blocks, caps and fails cleanly, a ring holds its
  bound, a pump drains, loops and answers a rewind, a failed feed culls the
  ring, a stop ends the pump quietly.
- `cargo test -p bri-net --test package_sync`: 18 passed, including E7b —
  a join skips the streamed file, the manifest and bytes are served on
  request, and an unknown package id is refused.
- `cargo test -p bri-package`: 72 passed, including the `stream_files`
  walker tests (only `stream` directories, code refused, budget capped).
- `cargo test -p bri-weapons --lib`: passed, including the new
  `stream_only` serde test (absent defaults false, set reads, unset stays
  out of what an Add-On writes back, a misspelling is refused).
- `cargo test -p bri-client --lib`: 833 passed, including the rewritten
  `stream_only_music_waits_for_the_host_until_it_arrives` — a held file
  loads as any music, a missing one records its stream spec, a non-ogg one
  fails at load, opening the feed holds the track as a pack sound, and
  ending the session ends every feed while its spec stays for a refetch —
  and the two aligned-start tests below.
- `cargo test --workspace`: passed (the `turning_footfalls` GPU capture and
  one slayer bot test fail intermittently on this checkout; both fail the
  same way without these changes and pass on rerun).
- `bri-addon-check content/speedkart-pack/gamemode_speedkart`: the content
  component checks clean (its rules companion's missing sibling Add-Ons are
  the pre-existing environment limitation of this checkout, unchanged).
  All 55 sound defs resolve; the 21 streamed ones are all `music` and all
  under `stream/`.
- `cargo fmt` clean; `cargo check --workspace` clean.

## What is next

- The streaming playtest passed: the join download skips the tracks, the
  first race prepare starts a track as soon as its header arrives, a network
  stutter stalls rather than ends it, and a replay restarts from the top.
  (The first run found the join-time identity demand and the ring stall
  below; both fixed.)
- Retest the aligned start below on two machines: a client-hosted Speedkart
  game with a guest joined, confirming both hear each round's song begin at
  the same moment (the host from disk and the guest from its feed alike),
  and a late joiner fades in at the next round's aligned start.

## Addendum: the first guest playtest found one more join-time demand

The first real guest join (a laptop running the guest content against this
machine's `bri-server`) reached the join download and then left the whole
`gamemode_speedkart` Add-On out: "Missing native resource
stream/music/speedkart_music_accelerate.ogg". The join listing had done its
job — the guest never pulled the track — but the weapon-content identity
(`WeaponContent::load_with`'s `native`, in `crates/net/src/content_identity.rs`)
still required every non-stock sound file to exist on disk, so the pack's
streamed defs — correctly absent on the guest — broke its load.

The fix skips `stream_only` sound defs there, on every side alike: the host
holds those files but must skip them too, or the `BRI_WEAPONS_V1`
fingerprint the join comparison checks would differ between the two machines.
The streamed bytes stay covered where they actually arrive — the stream
manifest carries each file's size and sha256 and the feeder verifies both.
A regression test (`streamed_music_is_not_required_on_disk`) loads a pack
whose streamed track is absent and asserts the def survives the load. Both
binaries must be the fixed build: an old side's fingerprint disagrees.

## Addendum: the second guest playtest found a stall that silence hid

Switching the host from the dedicated `bri-server` (which cannot start a game
mode — `dedicated.rs` hardcodes `mode: None`, a pre-existing limitation this
work does not touch) to a client-hosted Speedkart game, the guest heard a
track for a couple of seconds and then went permanently silent — no later
round's song played either.

The cause was a lost wakeup in the pump's ring, not the network. The mixer
drains the ring with `PumpRing::pop`; a track longer than the ring's buffer
(48 000 × 4 interleaved samples, ~2 s) fills the ring, and the pump then
blocks in `push_blocking` on the ring's condvar waiting for room. `pop` moved
samples out but never notified that condvar, so the blocked pump was never
woken: the ring filled once, the pump stranded in the wait, and once the
buffered tail was heard the track stayed silent forever. Short tracks and the
fake decoders in the unit tests never filled the ring, so nothing caught it;
the real Speedkart tracks (~3–4 min) always do.

The fix is one `notify_all` in `pop` when it moved a sample — the drain is
what makes room, so the drain is what wakes the producer. The new end-to-end
suite `crates/audio/tests/live_stream.rs` feeds a real ogg track (longer than
the ring) chunk by chunk while the engine mixes it, and covers the whole
sequence a session puts a stream through: it plays and loops across its end
without ever being culled or finished, a crossfade replay restarts it without
killing it, and a rewind still answers when the ring is full and no voice is
draining it. All three fail on the old code and pass on the fix.

## Addendum: the room now starts the song together

Streaming worked, but the players did not hear it together. `MusicPlay`
carries no timestamp and each side began when its own copy landed: the host
from disk the instant the notice arrived, a guest once its feed's first bytes
had decoded a header (~a second later on LAN), and every round transition
restarted each of those at a slightly different moment. The fix the player
asked for is an **aligned start**: the room waits one shared beat, then
everyone begins the song at the same instant.

There is no clean server clock the audio path can read, so the alignment is
a client-side heuristic rather than a protocol field: `MusicPlay` is
unchanged, and each client stamps the request it *received* with
`Instant::now() + MUSIC_ALIGN_LEAD` (one second). Everyone waits the same
lead from arrival, so the starts land together within network jitter — far
tighter than "whenever each feed happens to be ready," and no server change
or clock sync is needed.

`ClientAudio::schedule_music` holds the request until its moment; `tick`
starts it when the lead is spent. A streamed feed still opens the moment the
request arrives (`begin_stream` no longer carries the request), so its header
can arrive *during* the wait and the track is ready to play the instant the
lead ends; a request whose moment comes before its header does simply waits
in the track and starts as soon as the bytes land. The host's on-disk track
and the guest's feed alike hold for the lead, so the room begins together. A
stop passes through at once and forgets anything waiting; a later request
replaces the waiting one; leaving the session clears the schedule with the
rest of the audio.

A player who joins mid-song is deliberately *not* snapped to the current
one: replaying it from byte 0 would put them out of step with the room — the
very complaint this fixes — so they fade in at the next round's aligned
start, which is what the authored fade-in is for. One-shot rule music and
fanfares ride the same lead; the sounds that must stay instant (gags, horns,
music bricks, the pack's songs) never route through `Notice::Music` and are
untouched.

Two tests cover it. `scheduled_music_waits_its_aligned_moment_then_starts`
shrinks the lead to watch the request wait, get replaced, fire when it is
due, and be dropped by a stop.
`a_streamed_track_holds_its_request_until_the_aligned_header_lands` opens a
real feed, lets the aligned moment come while the header is still on the
wire, and starts the track the moment the ogg lands.

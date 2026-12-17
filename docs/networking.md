# Native multiplayer foundation

Implementation reference with dated transport/protocol milestones. Numbered
protocol/content identities and benchmark counts below belong to those
milestones. The current wire version is computed in
`crates/net/src/protocol.rs`; players should follow
[hosting and joining](TESTER-GUIDE.md#playing-together).

`bri-net` runs the same `bri-sim::Session` used by local headless tests. Quinn
provides QUIC with a reliable ordered control stream and unreliable movement/
pose datagrams.
The runtime dependency graph contains no Torque readers.

## Authority and replication

- Protocol 7 carries the server-owned five-slot tool inventory and selected slot
  to reliable checkpoints/deltas, including late join. Equip commands contain
  only a slot; the established connection determines the actor. Invalid owner
  membership, duplicate item IDs and invalid selected slots reject a delta
  before world mutation. It also replicates mounted image/state, projectiles and
  dropped-item views, with reliable sound/effect/animation/shell cues. Native
  Gun firing and projectile late join are tested through real QUIC. The client
  draws held, dropped and projectile items (`crates/client/src/world_items.rs`)
  and shows tool names/icons in the HUD (`crates/client/src/item_ui.rs`).
  Runtime content identity 8 includes native weapon definitions/resource bytes;
  identity 9 adds the item presentation pack.
- The host assigns owner IDs. Commands cannot supply positions for the player,
  privileges or owner identities. Build transforms remain validated against
  authoritative reach, geometry, support and permissions.
- Reliable messages carry actions, results, checkpoints and dirty-brick deltas.
  Native source records remain on the host; public brick state preserves
  supported gameplay properties and events.
- Wire format: one codec (`codec.rs`). Every message is MessagePack with named
  fields, strictly decoded (a buffer is exactly one message); server frames are
  zstd compressed. Datagrams (movement, poses, vehicles) are bounded to 1,100
  bytes so any encodable one fits a minimum-MTU QUIC path.
- World transfer: a Welcome or MapChanged checkpoint carries everything but the
  bricks, plus `world_bricks`, the count that follows as `WorldChunk` frames of
  at most 4,096 bricks and 8 MiB by `Brick::stored_bound` (stress campaign
  W7: a count alone let about 30 event-heavy bricks overflow a frame, so no
  client could join). The authority loop takes only an O(1) snapshot of the
  persistent brick map (`bri_world::Bricks`, an `imbl::OrdMap`); stripping
  source records, chunking and compression run on a blocking thread, and the
  peer's writer sends the frames at that point in its ordered stream. Clients
  assemble with `WorldAssembly`, which accepts exactly the announced bricks
  (no duplicates, no overrun) before building the replica, and emit
  `ClientEvent::MapChanging` at a map change's head. There is no world size
  ceiling beyond `MAX_BRICKS`, and joins no longer stall other players.
- Congestion control is BBR: random loss (Wi-Fi, mobile) is not congestion,
  and loss-based Cubic stalled reliable replies for seconds at 5% loss in the
  soak test (`tests/soak.rs`, through `impair::ImpairedLink`).
- Replica worlds are the same persistent map: publishing a new world revision
  to the frame thread after an edit is O(1) (6 us on Golden Gate, was 12-21 ms
  of deep copy on the network worker that also sends movement).
- Protocol version 4 retains optional validated yaw/pitch snapshots on reliable
  actions. The native client captures body aim at dispatch, so look/fire/look
  sequences remain correct even when the movement channel only delivers the
  final look. Server-owned position, reach and permissions still apply. Action
  aim does not change body orientation, movement intent or movement acknowledgments.
- Avatar appearance is a reliable catalog-validated command owned by the sending
  connection. Checkpoints/deltas carry active outfits separately from movement
  datagrams; rejected choices preserve the previous complete appearance. Late
  join and same-process authenticated resume retain outfits. Preview never sends
  this command. Replicas validate bounds/owner membership before applying deltas.
- Movement datagrams carry separately sequenced intent. The motor runs at 120 Hz;
  snapshots and reliable world updates run at 20 Hz. Input expiry stops unattended
  movement after 60 simulation ticks.
- While an admin, spy or death camera has control, movement datagrams also
  carry the client's camera view (eye, yaw, pitch). The server keeps it as the
  connection's camera transform: `DropPlayerAtCamera` (F7) lands there, and
  free cameras stream to everyone as unreliable `Orb` datagrams with the poses,
  so other players see the v20 `cameraImage` glow. The worst-case codec test
  bounds both within the 1,100-byte datagram budget.
- Clients reject replication gaps and invalid deltas before mutating their world.
  Remote pose history ignores older ticks and interpolates yaw across its seam.
- Local prediction reuses the player motor, retains at most240 unacknowledged
  inputs, restores an authoritative pose including jump-edge state, then replays
  pending inputs. It does not advance unrelated dynamic bodies. The windowed
  client runs it against a mirrored collision world and blends out visual
  corrections (`crates/client/src/motion.rs`).
- TLS verifies an explicitly supplied host certificate. Random 256-bit reconnect
  credentials resume an existing owner; old numeric Blockland IDs confer no
  authority. Server lookup stores credential hashes. Resume credentials last for
  one server process and are bound to the principal that received them. The
  game's automatic rejoin after a lost connection presents its credential;
  when the host has not yet timed the old connection out, the credential and
  principal together replace that stale connection, so the player keeps their
  number. A credential the host does not know falls back to a fresh join. A host can keep a persistent certificate, and a world's
  owner table maps each player's durable principal to their owner number, so
  ownership survives a restart.
- Limits:64 peers, bounded channels, 64 KiB Hello, 16 MiB compressed frames,
  128 MiB decoded frames and bounded zstd window. These are working limits, not
  proven maximum-load capacity.
- Protocol 26: a connection's `JoinBegin` names its purpose. `Download`
  connections fetch packages before a join (see
  `docs/architecture/packages.md`, "Distribution") and hold their own
  admission slot: 16 in total, 2 per address.
- Admission is budgeted per origin, so no one source can exhaust a pool that
  other players need (stress campaign W1, `docs/stress-lab/weakness-ledger.md`):
  - Connections that have not joined yet are bounded to 64 in total and 8 per
    source address, and the whole pre-join exchange shares one 10-second
    deadline. When half the pending slots are taken, unvalidated sources must
    first answer a stateless QUIC Retry, so spoofed addresses cannot hold slots.
    A joined player no longer holds a pending slot; joined players are bounded
    by the player limit.
  - Command bodies are reserved from the declared length before allocation and
    held through dispatch, against the sending peer's own 4 MiB allowance
    (each command costs at least 512 KiB of it, so at most 8 are in flight).
    A player command may be at most 4 MiB (the worst native event list is
    about 2.4 MB). Larger bulk requests (build loads, up to 64 MiB) are only
    accepted from a peer the host currently regards as administrator and draw
    on a shared 128 MiB bulk budget; anyone else declaring one is disconnected
    with the reason before a body byte is read. The client refuses such a
    request locally. Body reads retain a 10-second deadline.

The clock uses actual monotonic elapsed time, retaining fractional ticks and
running up to 8 catch-up steps per wakeup. Coarse Windows timer wakeups previously
slowed gameplay (144 ticks in a two-second smoke); the corrected smoke reached241
ticks with zero dropped ticks. Longer stalls discard excess debt and record it
as `dropped_ticks`. Checkpoint preparation is off the authority loop (see
World transfer above).

## Hosting and joining

Joining needs only the game port. The host's certificate is pinned by the
client (saved pin, LAN listing, an invite's key, or trust on first use), and
the protocol's `Challenge` carries the server listing so the join list and the
host's reachability check can probe a server over the game port without
joining. Internet hosts and non-loopback dedicated servers ask the router to
forward the port (UPnP, then NAT-PMP), take their public address from the
router, probe it, and tell the host in plain words whether friends can reach
them. No outside service is contacted. See
[architecture/hosting.md](architecture/hosting.md).

## Live voice chat

Voice travels as QUIC datagrams beside the movement and state datagrams
(`crates/net/src/voice.rs`). Every voice datagram starts with the marker byte
0xC1, which MessagePack never uses, so readers tell voice apart from a
movement or state datagram without decoding. The payload is opaque to the net
crate: 20 ms mono Opus frames, targeting 24 kbit/s (at most 256 bytes including a one-byte talk-spurt marker).

- Upstream carries `marker, direction, sequence (u16), payload`; downstream
  adds the speaker's owner, position and route generation, stamped by the host
  from its own state, never believed from the client. All little endian.
- Packages choose eligible listeners and positional/global playback. Spatial
  routes also enforce their server-selected distance limit when relaying.
- Capture-clock sequence numbers advance through silence and lost capture frames.
  Audio is limited to 60 frames/s, burst five; activity has its own 6/s allowance.
  Replayed/duplicate upstream sequences are rejected. Voice never waits for space
  in the shared simulation event queue. Captured, relayed and received audio older
  than 100 ms is dropped. The 256-frame receive inbox also bounds memory.
- QUIC encrypts and congestion-controls voice with the existing connection.
  Voice sends leave 8 KiB of datagram queue space for movement/state traffic.
  A two-frame initial playout buffer reorders packets before Opus decoding;
  explicit talk-spurt markers reset both codec states; the following packet supplies in-band FEC when present, otherwise bounded PLC
  conceals loss. A packet window of five frames prevents growing latency.
- The mixer admits 32 sources (31 remote speakers at the requested server size).
  Its linked limiter keeps crowded mixes finite without hard clipping. A local
  or host mute purges already buffered audio and speaking state immediately.
  Host moderation follows the verified principal through rename/reconnect for
  the server session; disconnected owner IDs are removed. Local mutes belong
  to the current connection and cannot affect an unrelated server.
- Microphones default to push-to-talk, which releases the key on focus loss.
  Voice Activation can send speech in an active voice session while the game
  is unfocused or minimized. A disabled server, main-menu preview or host mute
  prevents transmission. Explicitly selected missing devices never fall back
  to another input. Device startup and teardown stay off the game thread.
  Master volume and background mute apply to received voice.
- Capacity is bounded, not a bandwidth guarantee. At an average 60-byte Opus
  payload, all 32 talking at once requires about 4.2 MB/s host application egress
  before QUIC/IP overhead; ordinary conversations cost much less. Real Internet
  and device quality remain human playtest checks. No acoustic echo cancellation
  or noise suppression is currently applied; use headphones for voice activation.
- Speech state rides separate `VoiceActivity` datagrams: upstream from a
  client, downstream keyed by owner with an active-speaking boolean. The host
  broadcasts them beyond proximity range so name tags can show who is talking,
  and expires stale active states.
- Wire changes are recorded in
  `crates/net/protocol-changes/proximity-voice-chat.md` and
  `crates/net/protocol-changes/voice-activity-indicator.md`; the client side
  (capture, playback, options) lives in `crates/client/src/voice.rs`.

## Executable host

```powershell
cargo run -p bri-net --release --bin bri-server -- content content/base/worlds-pass-006/<world>.world.json artifacts/native-network/server-clock-smoke 127.0.0.1:0 2
```

The arguments are `<content-root> <world.json | resume> <state-dir>
<listen-address> [run-seconds]`; `resume` continues from the newest world the
server saved in its state directory. The server loads the packages its
`packages.json` lists (the base game's list, `crates/package/base-packages.json`,
and the installed default Add-Ons when the root has none) and hashes each one into its environment
(`docs/architecture/packages.md`). A joining client sends its shared and
client packages. When a shared package differs, the first join attempt is
refused naming every differing package; the client fetches the server's
copies and joins again with `accept_differences`, which the server accepts,
telling the player whatever it could not provide. Differences in client-only
(presentation) packages are allowed and told to the joining player in chat.
`host.json` records the environment.

The optional final duration bounds a headless smoke. Without it the host runs
until Ctrl+C. Public host metadata and certificate go to the supplied state
directory; shutdown publishes a new native save without replacing existing
revisions. Both saved source provenance and supported state survive the smoke;
only tick/revision advance. Map geometry, native water and clearance-checked spawn
candidates are loaded. Runtime content identity v8 added validated weapon definitions
and every declared converted native resource byte to the v7 foliage placement/textures
and audio/weather definitions/texture/clip bytes, as well as the complete effects
pack (definitions, bindings/composites and all declared original texture bytes),
and verifies their declared native checksums. Weapon resource hashes in the pack are
original-file provenance, so v8 fingerprints actual converted bytes without comparing
them to the original DTS hashes. Weapon loading bounds the manifest to 32 MiB,
resources to 4096 entries/64 MiB each, and total bytes to 512 MiB, with canonical
package containment. Host and join reject on-disk weapon catalog replacement during
an App lifetime; restart loads a new catalog. The host installs all 21 native item
choices and weapon definitions before accepting peers and resolves known imported
item display names while preserving unresolved references and source records.
Content identity v9 additionally verifies presentation schema2, the checksum-pinned
item-physics schema1 metadata, all21 item/model bounds and every declared native
presentation model/texture checksum. The host installs these authored bounds after
weapon definitions and before peers join; metadata reports initial static-item
count.
No renderer or original-file reader is required by the dedicated loader.
See [item startup integration](research/item-spawners/startup-integration.md) and
[checked physics startup](research/item-spawners/item-physics-startup.md).
The protocol wire version (`VERSION` in `crates/net/src/protocol.rs`) is independent of content identity version 9.
Content digest domains distinguish older packs before entering a session.
Pending scene objects and finite terrain coverage are disclosed in host metadata.

Content matching uses a versioned full fingerprint of native brick definitions,
collision/mesh bindings, the flat map bundle, the brick-material manifest and all
declared original surface/print/icon image bytes, plus the effect catalog and
referenced effect textures. Changed material/effect content rejects joining;
paths on disk do not contribute to the digest. The dedicated host installs the
same print/light/emitter tool catalog as the client-hosted server, including the
original Letters/A default. `fingerprint_runtime` adds the avatar rig, customization
tables and every declared face/decal/surface image in a V3 domain, checking hashes.
A joining client downloads the server's missing Add-Ons before it joins, and
asks the player first when the download is large (`crates/net/src/client.rs`).
Earlier fingerprints remain for diagnostic probes.

## Evidence

`cargo test -p bri-net --locked` exercises actual loopback QUIC clients: two-player
building, denied unauthorized edits, chat, exact late join, deletion replication,
disconnect/resume with ownership retained, wrong certificate/content/credential
rejection, movement acknowledgements and stale-input stopping. Codec/replica tests
cover truncation, frame bounds, invalid/gapped changes and reordered poses.
An additional loopback test pipelines opposite-facing tool inspections without
any movement datagrams; each hits its own target and leaves body aim/input
acknowledgments unchanged. Simulation tests reject invalid aim and replay while
preserving ownership checks.

A real QUIC test submits a full list of 1,024 event rows (`MAX_EVENTS_PER_BRICK`),
verifies live replicas, late join and native save/reload, and rejects an
over-limit edit atomically.
Oversized local serialization writes no partial frame and the connection remains
usable. A maximum escaped native event payload fits the larger command bound;
Hello stays small. Separate transport tests exercise admission/retained permits
and immediate oversized-length rejection before allocation. This verifies large
event edits, not relay scheduling, fair execution or bot-load performance.

Protocol 4 adds host capability authentication, administrator status in Welcome,
build snapshot/append commands and append-only palette deltas. Invalid palette
extensions and bricks reject together before replica mutation. Tests cover an
unprivileged first localhost connection, invalid host credential, host resume,
imported-owner isolation, exact colors/events, live clients and late join. A native
build request exceeding the old 16 MiB cap traverses real QUIC and exports with
all opaque source records intact. Reply serialization failure returns an error
instead of terminating the authority loop. Working save/load admission is four
requests per 120 ticks across the server; this is not a performance guarantee.
Host capabilities remain private in process, absent from public host metadata.

`build_load_probe` appends Demo House and Golden Gate Bridge into an already
running server, checks late join and native export, and reports acceptance time,
replication time and dropped ticks. It includes authored brick collision but no
map or render workload. It does not establish smooth multiplayer loading.

```powershell
cargo run -p bri-net --release --locked --bin build_load_probe -- content/base/stock-catalog-004 content/base/maps-pass-008 content/base/worlds-pass-006 artifacts/native-build-load/report.json
```

`cargo test -p bri-sim --test prediction --locked` exercises controlled 100 ms
correction delay and 20% input loss, final authoritative convergence, bounded
history and unchanged unrelated dynamics. It is not a WAN impairment test.

```powershell
cargo run -p bri-net --release --bin network_probe -- content/base/stock-catalog-004 content/base/maps-pass-008 content/base/worlds-pass-006 artifacts/native-network/integration.json
```

Release loopback results on Maxwell's Windows/Ryzen7800X3D machine:

| Native save | Bricks | Public checkpoint JSON / zstd bytes | First / late join |
| --- | ---: | ---: | ---: |
| Demo House |150|52,191 /2,397|3.45 /2.09 ms|
| Golden Gate Bridge |44,465|14,763,326 /561,476|103.29 /104.59 ms|

Both compare exact public world state and send chat after joining. These probes
omit map geometry and spawn players away from the build to isolate transport;
the separate host smoke loads the actual Bedroom map. Timings are single local
runs, not WAN, frame-rate,64-player or platform-portability evidence.

## Known gaps

Action timeouts currently require client teardown/reconnect because their outcome
can be unknown. Imported provenance is retained server-side but unsupported rows
need an explicit UI metadata path. Full multiplayer acceptance remains unchecked.

Voice policy updates: enabled authorized packages select recipients and positional/global playback through a bounded read-only hook. Each listener receives private reliable `VoiceRoutes` state, and audio/activity datagrams carry a per-route generation. Revocation purges buffered speech and rejects older packets; unchanged routes retain continuity. See [voice policy](modding/voice.md).

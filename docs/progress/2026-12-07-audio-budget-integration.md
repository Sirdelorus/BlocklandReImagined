# 2026-12-07 Audio budget: shipped tuning and integration fixes

Follow-up to [2026-11-15-audio-soft-voice-budget.md](2026-11-15-audio-soft-voice-budget.md)
on `bionic/audio-budgeting`. That entry's soft/hard-cap engine worked at the
unit level (the full `cargo test -p bri-audio` suite was green before this
pass). This pass wires the client to the tuning Robbin asked for — "more
intelligent than just haphazardly doubling the sound slot limit" — and closes
the integration gaps that would have kept the new system from working
consistently or being observable in-game.

## Client tuning: 16 full-mix / 48 hard cap / -3 dB per rank

`ClientAudio::load` had been set to `max_real_voices = 32`,
`max_mixed_voices = 64` — a literal doubling of the slot caps (vanilla mixes
16 voices: `docs/research/audio/runtime-model.md`; git history shows 16 real +
128 virtual from the engine's first commit — the budget was never 8). The
shipped config now keeps the full-mix budget at the vanilla 16, so loud, close
sounds stay exactly as legible as before instead of muddying, and raises the
hard cap to 48 (the top of the earlier entry's suggested 32..48 range). Voices
ranked past the budget up to the cap demote — 0.708 ≈ −3 dB per rank, centred
pan, distance attenuation kept — rather than being ignored; past the cap the
vanilla culling rules still apply. The numbers are set explicitly in
`crates/client/src/audio.rs` so the intent survives default changes.

## Engine consistency fixes

- `set_music_enabled` still decided whether re-enabled music takes a real slot
  against the *full-mix* budget (`max_real_voices`) — the one slot path never
  migrated when the soft budget landed. Under the shipped 16/48, re-enabling
  music with 16–47 live voices would virtualize it (silence, waiting out the
  uncull delay) instead of mixing it demoted — dropping the sound, exactly
  what the soft budget exists to avoid. It now gates on `max_mixed_voices`
  like `start` and `revive_virtual`; the same block's `refresh_demotion`
  demotes the music voice when it ranks past the budget. New test
  `reenabled_music_mixes_under_the_soft_budget` in `tests/demotion.rs` locks
  this in; it was verified to fail against the old gating (4 real + 1 virtual
  instead of 5 real + 0 virtual) and pass with the fix.
- `refresh_demotion` allocated its ranking `Vec` once per mix block — on the
  render/device-callback thread, against the mixer's documented "no allocation
  in steady state" contract (module header of `crates/audio/src/engine.rs`).
  It now refills a scratch buffer retained on the `Engine` and sorts with an
  explicit (score descending, voice index ascending) tie-break via
  `sort_unstable_by`: the same ranking the previous stable sort produced,
  deterministic, allocation-free in steady state.

## Observability

`demoted_voices` was published on `AudioStats`/`SharedStats` but displayed
nowhere (the earlier entry's "probes overlay" claim was aspirational — the
console was the only consumer of the counts). The console `stats` command now
reads `Audio: N real (M demoted), V virtual voice(s)`, so a playtest can
confirm the budget is live (M > 0 in dense scenes) without a debugger.

## Commands and evidence

- `cargo test -p bri-audio`: 87 tests green (86 + the new music test),
  including all of `tests/demotion.rs`.
- Regression proof: temporarily reverting the `set_music_enabled` gate to
  `max_real_voices` makes `reenabled_music_mixes_under_the_soft_budget` fail
  (`(real, virtual) == (4, 1)` vs expected `(5, 0)`); restored afterwards.
- `cargo fmt -p bri-audio -p bri-client`: applied.
- `cargo clippy -p bri-audio --all-targets -- -D warnings`: clean.
- `cargo clippy -p bri-client --all-targets -- -D warnings`: clean.
- `cargo test -p bri-client --lib -- audio:: console::`: 27 passed, 0 failed
  (1 pre-existing ignore), including the music-culling and defaults tests.
- `cargo build --release -p bri-client`: finished `release` profile in 6m31s;
  `target/release/bri-client` (521 MB, `dev-2026-11-23 (bc04ac8fc)` + working
  tree) rebuilt 2026-12-07 18:10. Only `bri-client` was built, per request.
- `./target/release/bri-client --check`: exit 0 — "Startup validation passed:
  14 maps, 170 brick definitions. No window or audio device opened." The
  warnings it prints are pre-existing content/Add-On findings (missing
  `vehicle-stereo` packages, unadapted map objects, 95 fallbacks), unrelated
  to audio; `--check` exercises `ClientAudio::load` (Null output), so the new
  16/48/0.708 config path constructs cleanly. Session log shows no audio
  errors.

## Dense-scene stress simulation

`crates/audio/tests/stress.rs` simulates the playtest scenario headlessly: a
scripted "big fight" (music + vehicle loops + a boom every block + a walking
listener) driven through the offline mixer at the exact shipped budget, with
per-block invariant checks, a 60-looper overflow past the hard cap, music
re-enablement under pressure, a bit-exact determinism replay, and five
hostile voice policies (zero/inverted budget, over-one/negative/NaN factor).
All six tests pass; the full `cargo test -p bri-audio` suite is 93 green.

What the simulation established (no engine bugs found):

- The hard cap holds under admission churn, eviction and revival: published
  `real_voices` never exceeds 48, `demoted_voices <= real_voices`, demotion
  engages in every over-budget block of the fight, and 60 loopers at a 48 cap
  settle at exactly 48 real + 12 virtual (loopers virtualize instead of being
  rejected) and revive to 40/0 after a fifth is stopped.
- The mix is deterministic: the same script on two runtimes produces
  bit-identical PCM and identical event counters, so demotion ranking and
  eviction cannot depend on hash order or wall-clock timing.
- Steady-scene budget arithmetic is exact (21 voices at 16/48 → 5 demoted),
  and the scene recovers to silence after `stop_all` and back to sound.
- The engine's config sanitization behaves as documented: cap raised to the
  budget when inverted, factor clamped to 0..=1 with NaN → 1.0.

One measurement for tuning, not a bug: at the *default* master volume a
45-voice dense scene reaches a pre-clamp peak of ~12 and ~88% of samples hit
the ±1.0 clamp. The synthetic bank is a single 440 Hz tone, so its voices sum
coherently — a worst case, not representative of varied game content — but it
shows the mixer has no soft limiter: hard clamping is the only protection if
a dense scene runs hot. Master volume, the cap, or a soft limiter are all
playtest-tuning levers; `AudioStats::peak` reports the pre-clamp level (by
design) so a playtest can watch it.

Two bugs the simulation itself surfaced (both in the harness, fixed): the
first version rendered past the 0.25 s boom's lifetime and asserted on a
snapshot where the finished voice had already been reclaimed; and it treated
`stats.peak` as post-clamp when it is intentionally pre-clamp.

## Playtest feedback: music priority (2026-12-08, second commit)

A playtest of a bot battle reported: *"Seems like the music and gunshots were
being demoted to protect the footsteps, when it should be the other way
around. I'd say bias towards louder sounds, but then the audio engine might
demote the sound of a decloak or similar. I think it'd be safe to put looping
sounds like music bricks above everything else."*

The code confirmed the inversion: **both** budget mechanisms ranked by pure
loudness at the ear (`score` = authored gain × bus gain × distance
attenuation) with no voice category.

- `refresh_demotion` ducked everything past rank 16: distant gunshots
  (attenuation craters their score) and modest-gain music bricks sank below
  close footsteps, so demotion concentrated on exactly the two sounds the
  report noticed.
- `quietest_real_below` (hard-cap eviction) parked the quietest real voice
  when something louder arrived — usually music. That is the earlier
  playtest's "music stopped a few times and resumed where it left off": a
  parked looper revives from the same cursor after the uncull delay.

The fix ranks Music-bus voices first in `refresh_demotion` regardless of
loudness (score order still decides within the group) and makes them
last-resort eviction victims: world sounds displace each other before music
is ever parked. Scope is the Music bus (music bricks, title music, rule
tracks), not all loopers — shielding ambient beds and engine loops could let
many loopers eat the budget. The decloak concern is real but needs per-sound
importance metadata in the content schema; that stays a follow-up. Gunshot-
vs-footstep ordering remains loudness-based: a distant gunshot is physically
quieter at the ear, and only the music-stopping quirk is gone.

Evidence:

- New `tests/demotion.rs` tests: `quiet_music_keeps_full_mix_over_louder_loops`
  (quiet music keeps its authored hard-right pan while louder centred loops
  absorb the demotion, anchored by a no-demotion control) and
  `loud_one_shot_parks_a_world_looper_not_music` (at the cap a loud one-shot
  parks the far world looper; the music handle never appears virtualized).
  Both were verified to fail against the pre-fix engine: the parked handle
  was the music (`SoundHandle(1)` instead of the far loop `SoundHandle(3)`),
  and the quiet-music scene rendered exactly symmetric (`L == R ==
  0.01876669`) — music demoted and centred.
- Test bank additions: a `tone_hi` 880 Hz clip (music energy sums in
  quadrature with the 440 Hz loops instead of interfering) and the
  `QuietMusicData` sound (gain 0.6, Music bus).
- No existing assertion changed: demotion/eviction counts are order-
  independent, and the tie scenarios already ranked music first.
  `cargo test -p bri-audio`: 95 green.

## Next

Audible tuning — the per-rank curve, whether 48 is the right hard cap, and
whether dense scenes need master headroom or a soft limiter — remains
Maxwell's/Robbin's playtest decision, as in the earlier entry. The console
`stats` line is the in-game probe; `cargo test -p bri-audio --test stress --
--nocapture` prints the clipping measurement. No playtest acceptance is
claimed.

Open follow-up from the 2026-12-08 feedback: per-sound importance metadata
(a priority field the importers fill per category) so quiet-but-important
cues like a decloak stop ranking below loud world sounds — the report's own
objection to pure loudness bias. Music priority is shipped; the rest of the
category work is not started.
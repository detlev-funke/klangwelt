# Architecture

Klangwelt lives in two repos: **klangwelt** (this one: `crates/`, `ui/`, browser version,
`tests/unit`, `tests/web`) and **klangwelt-desktop** (Tauri shell `app/`, `tests/e2e`,
release), which includes this repo as the Git submodule `klangwelt/`. Paths such as
`app/src/…` and `tests/e2e/…` refer to klangwelt-desktop.

```
┌ ui/  TypeScript, Web Components, Canvas ─────────────────────────────────────┐
│  transport · tracks · timeline · panels              (signals, no framework) │
│  dock.ts: dock system – Tracks · Clip · Analysis · Sound · Library · Chat    │
│  bridge.ts: one method → command mapping (coreBackend) for both shells       │
│     ├─ Desktop: Tauri IPC (invoke + events)                                  │
│     ├─ Browser: web/host.ts → Web Worker → klang_web.wasm                    │
│     └─ mock.ts: mock backend for UI work (?attrappe)                         │
└─────────────┬──────────────────────────────────────────┬─────────────────────┘
┌ app/  Tauri 2 (shell) ──────────┐   ┌ crates/klang-web  WebAssembly (shell) ───┐
│  Host: Tauri events, folders    │   │  Host: postMessage, /Klangwelt/… (OPFS)  │
│  Desktop only: window, Explorer,│   │  kw_invoke · kw_mcp · files · status     │
│  loading/managing libraries,    │   │  Engine → AudioWorklet                   │
│  MCP server (HTTP), command line│   │  (crates/klang-worklet: mixer)           │
└─────────────┬───────────────────┘   └──────────────────┬───────────────────────┘
┌ crates/klang-app  shared core ─────────────────────────▼───────────────────────┐
│  commands.rs: the one command table (name + JSON) · agent.rs: MCP tools        │
│  AppState: Session (project+undo) · AssetPool (audio, caches) · Engine         │
│  sync_engine(): project → arrangement (audio + live notes) → Engine            │
│  Harmony · Fugue · Rhythm · Song · Sound · Analysis · Export · Projects        │
│  host.rs (platform) · vfs.rs (files) · clock.rs (clock)                        │
└────────────────────────────────────────────────────────────────────────────────┘
┌ crates/klang-core ┐ ┌ crates/klang-dsp ───┐ ┌ crates/klang-engine ┐ ┌ crates/klang-music ┐
│ Project model     │ │ FFT, YIN, notes,    │ │ Renderer (mixer,    │ │ MusicXML/MXL,      │
│ Command + apply   │ │ onsets, tempo,      │ │ reverb, metronome), │ │ melody index,      │
│ Undo/Redo, JSON   │ │ WSOLA, resampling   │ │ Engine: cpal thread │ │ theory, analysis   │
│                   │ │ plucker, drums,     │ │ (desktop) or        │ │ folder index       │
│                   │ │ bass, sound metrics │ │ worklet (browser)   │ │                    │
└───────────────────┘ └─────────────────────┘ └─────────────────────┘ └────────────────────┘
```

Desktop and browser share the core; only the shells differ
(details and what is missing in the browser: [WEB.md](WEB.md)). A new UI
command belongs in `crates/klang-app/src/commands.rs`, a new agent tool in
`crates/klang-app/src/agent.rs` – then it is available on both platforms.

## Principles

* **The project state lives in the Rust core.** The UI displays a snapshot
  and sends commands. Every command (`klang_core::Command`) is JSON, e.g.
  `{"type":"setTrack","trackId":3,"patch":{"gainDb":-6}}`. The agent gets
  exactly this interface via MCP.
* **Track groups** (`project.groups`, `track.group`): a group's level adds to
  its tracks', its mute and solo act on all of them. Whatever plays, exports or
  describes the mix asks the project – `Project::is_audible`, `audible_tracks`,
  `track_gain_db` – never `track.mute`/`solo`/`gain_db` alone. The track list
  and the timeline lay out their rows with `layoutRows` (ui/src/pianoroll.ts):
  a group's row before its tracks, folded groups without them.
* **Undo/redo** comes about automatically: for every command, `apply` returns
  the inverse command. Control gestures merge into a single step (`merge`).
  The steps form a tree with checkpoints and variants – see "Change history".
* **Real-time rules:** Nothing is allocated, locked or freed in the audio
  callback. New arrangements arrive via a lock-free ring buffer; old ones go
  back via a second ring buffer to be freed – so do the clips of finished
  live voices (`Garbage`). Voice slots, string delay lines and sound shaping
  chains are allocated when the mixer is created.
  * On Windows the engine sets the audio thread to
    `THREAD_PRIORITY_TIME_CRITICAL` itself (cpal 0.15 tries to, but passes a
    thread ID instead of a handle). Without this, up to 170 ms of audio per 3 s
    went missing under full load (pre-rendering on all cores); measurement:
    `cargo test --release -p klang-engine --test audio_unter_last -- --ignored --nocapture`.
* **Jumps without clicks:** Every change during playback sends a new
  arrangement (note clips are played live – see below –, on a tempo change
  only audio clips are re-stretched). The renderer does not switch hard but crossfades linearly
  over 15 ms (`FADE_SECS`): the old state keeps sounding at its position and
  fades out, the new one fades in. Identical content stays unchanged
  (sum 1), different content does not jump.
  * Tempo and arrangement travel as **one** message
    (`RtMsg::Arrangement { arrangement, tempo }`, in the browser `wire::Kind::Arrangement`
    with a tempo header), so that no block runs with the new tempo but the old sound.
  * Jumping (`Seek`) during playback is crossfaded too; up to eight
    transitions can overlap. The arrangement that has faded out goes back via
    the return channel to be freed – here too without allocation in the mixer
    (unit test with a counting allocator).
  * Measured with the demo project (`tempo_sprung_messen` in `state.rs`):
    with hard switching the signal jumped by up to 0.84 per tempo step;
    with crossfading, every sample step stays within 0.002 of what the old
    or new signal does anyway.
  * Live voices belong to the state they were started in and fade out
    with it; the new state picks up the notes sounding at its position.
  * The tempo field does not queue up steps: while a step is running,
    only the newest value is remembered and sent afterwards.
* **Looping:** The engine keeps the loop in beats (`RtMsg::Loop`), so that it
  survives tempo changes.
  * The callback splits a block at the loop end and jumps to the start.
  * Starting past the end plays on unhindered.
  * The app (`AppState::apply_loop`) passes on the selected range, otherwise
    the whole piece (up to the end of the last clip, rounded up to whole bars).
    This is recalculated after every project change.
  * On/off and range are in the snapshot (`engine.loopOn/loopRange`),
    not in the project.
* **End of the piece:** Without a loop the engine stops at a stop point
  (`RtMsg::StopAt`, in beats): the end of the selected range (the playhead
  jumps back to its start), otherwise right where the last note or audio clip
  ends (`SongEnd` in `state.rs`, in the snapshot as `engine.endBeats`). There
  the playhead stays: the keyboard entry's mark follows it, so typing goes on
  at the end, and the voices ring out on their own. Play from there (or from
  past it) starts at the beginning again, behind a range at its start – the
  renderer decides that on `Play`, so a seek sent right before counts.
* **Preview** (library, chords, notes) runs alongside the transport. The
  status reports `previewing` while it sounds; this turns the library's listen
  button into a stop button, which switches back afterwards.
* **Expensive processing offline:** Tempo adjustment (WSOLA) and pitch are
  precomputed and cached when they change, not in the audio thread.
  * Whatever is missing after a change (stretched audio clips) is
    rendered in parallel by `prerender` on the desktop; large resampling jobs
    are split across several cores by `stretch::resample` itself (same result
    as in one piece). In the browser both run sequentially.
  * The resampler advances the sinc and window angles from filter tap to
    filter tap instead of computing `sin`/`cos` at every tap.
  * A tempo step with the demo project (two 48 kHz audio clips, one
    melody) took 335 ms at 44.1 kHz output, now about 40 ms; at
    48 kHz 65 ms, now 23 ms. Measurement:
    `cargo test --release -p klang-app -- --ignored --nocapture tempo_schritt`.
* **Note clips are played live** (`klang_dsp::live`, `klang_engine::live`):
  nothing is rendered beforehand – generating a song, a tempo change or an
  edit take effect immediately, also in the browser.
  * The core prepares each note clip once (`LiveNotes`: notes in beats,
    instrument as `Patch`, sound shaping as `Shaping`, what a note needs
    from its neighbours – bass glide, choked hi-hat –, the organ's
    wavetables). The preparation holds for every tempo and is cached per
    clip (`AssetPool::live`); `NoteClip` places it on a track.
  * The mixer starts a `Voice` per note in the block where it begins
    (positions in beats at the current tempo). Voices write into their
    track's running sound shaping chain (`FxChain`: distortion → warmth →
    shimmer → roughness → color → distance → width), which feeds the mix and
    the reverb.
    512 voices (96 of them with plucked strings), 128 chains; when they run
    out, the voice sounding longest makes room.
  * A track that pauses stops its chain; when it continues, the chain catches
    up on the pause (delay lines empty, modulation on).
  * Starting or jumping into the middle of notes picks them up
    (`Live::chase`): envelopes continue at their place, plucked strings lose
    the energy they would have lost meanwhile; picked-up voices fade in over
    4 ms. Stop, a loop jump and the end of a selected range let the voices fade
    out over 15 ms; at the end of the piece they ring out with their release.
  * The voices are the instruments' offline functions sample for sample
    (tests compare them: difference below 10⁻⁶, the chain below 10⁻⁴);
    previews, the wave view and the export (`render_offline` runs the same
    `Renderer`) use them too.
  * In the browser a note clip travels once to the AudioWorklet
    (`wire::Kind::Notes`, organ tables as buffers); arrangements refer to
    it by its ID.
  * **When live playback can't keep up, clips are pre-rendered.** The mixer
    reports the share of its real-time budget it needs (`EngineStatus::load`;
    desktop: time of the audio callback, browser: the worklet measures its
    processing time with `Date.now` and whether its blocks come late over a
    second). Above 80 % for 300 ms while playing, `AppState::tick` (called by
    the shells every 20–33 ms) picks the most expensive note clip that sounds
    within the next 10 s and renders it step by step (`StepRender`: the same
    voices, 6 ms per tick, so commands and status keep flowing). Then it plays
    from its buffer like an audio clip (`AssetPool::prerendered`, keyed with
    the tempo). Below 60 % no further clip is taken. A new tempo or an edit of
    the clip plays it live again. The status shows `load` and `prerendered`;
    the command `simulate_load` lets tests trigger it.
  * Measured with the five song templates (`live_song_messen` in
    `state.rs`): generating takes 2–8 ms (before: 1.5–1.9 s on 8 cores);
    live mixing needs 2–5 % of the real-time budget, the longest
    block 18 % (native, blocks of 128 frames).
* **No third-party DSP libraries:** FFT, YIN, onset detection,
  time stretching, resampling and synthesis are written in-house and tested.

## Timeline (`ui/src/components/timeline.ts`)

One canvas for ruler and tracks; gestures are a `Drag` state:
* `pan`: dragging the ruler moves `viewport.scrollX`; without movement the
  click sets the playback position.
* The **horizontal scrollbar** (`.tl-hscroll`, an element over the bottom edge of
  the canvas) stands for the piece: up to the end of the last clip rounded up to bars,
  plus two bars or a quarter of the view, and always at least up to the end of the view
  (`hScroll` in `ui/src/editmath.ts`). Dragging the thumb keeps the scale of the
  gesture's start; a click beside it pages by 90 % of the width; the mouse wheel over it
  scrolls through time.
* `range`: Shift/Ctrl selects a time range; the grid is beats, or bars when
  zoomed far out. On release it goes to the core via `set_loop_range`.
* `marquee`: selection rectangle on an empty lane. `noteSel` only holds notes
  of one clip: the clip under the starting point, otherwise the one with the most hits.
* `notes`: moving or resizing. A plain click never places a note: Alt+click
  does (dragging sets the length), and so does a double-click on an empty lane.
  Placed next to a clip, it goes into the nearest note clip on the track, with
  a start position relative to that clip's beginning, negative if need be.
  Moved notes whose pointer leaves the track's visible lanes (above or below them,
  under the ruler or the scrollbar, left or right of the canvas) would land where
  nobody sees them: while outside they are drawn as deleted (red, dashed) with the
  tip "Release: delete …" (also `data-drag-info`), and releasing there deletes them
  in one undo step (`#outsideLanes`, `#deleteDraggedOut`). Back inside, they move as usual.

**Note entry** (`ui/src/noteinput.ts`): `addNoteAt` adds one note at a project
position – into the clip there, else into the nearest note clip (it grows like
below), else into a new clip – as one `batch` command named after the note.
The double-click and the keyboard entry mode use it. Keyboard entry (`entry`:
track and position, null = off) is switched on next to the piano of a piano
roll; `handleEntryKey` runs in app.ts before every other shortcut. Keys count
by position (`KeyboardEvent.code`), the piano labels them with the letters of
the keyboard layout (`navigator.keyboard.getLayoutMap`, else US letters). Typed
notes queue up so that each one is added to the snapshot of the one before.
The shortcut line (`.keys-hint`) sits right below the last track; while
typing it lists the mode's keys.

**Length of new notes** (`noteValue` in noteinput.ts): Auto or 1/1 … 1/32,
plain, dotted or triplet – chosen next to the piano (`.note-values`; in the
slim header of a phone one button `.nv-compact` with a menu) or with the digit
keys while typing (1–6, "." dotted, "," triplet, 0 Auto). `valueBeats`
converts it with the time signature's beat unit. Typed notes get `entryStep`
(the value, else the grid of the zoom) and the mark moves on by it; clicks and
the playhead still put the mark on the grid of the zoom (`entryGrid`).
Double-click and Alt+click use `newNoteLength` (Auto: the last drawn length).
The piano (`pianoKey`) adds its note with keyboard entry on – and without it
when the playhead stands at the end of the piece (`atPieceEnd`, compared with
`engine.endBeats`): the note is appended there and the playhead moves behind
it, so the next key appends after it; Shift joins the note before (chord). The
`appended` chain bridges the moment until snapshot and status have caught up
(fast clicks).

**Touch in the piano roll:** pressing an empty spot inside a clip keeps the
note selection until the finger moves (selection box) or lifts (a tap clears
it) – so holding opens the menu for the selected notes, like a right-click.

**The clip grows along:** `clipSpan` (in `ui/src/editmath.ts`, pure and tested
in Node) computes how far the clip has to grow in whole bars: to the left at
most to the project start, to the right up to the last note.
* While dragging, the timeline already draws the outline as a dashed line.
* On release, `#commitNotes` sets the clip start and the notes in one
  `batch` command, i.e. one undo step. If the clip grows to the left, the
  notes shift by the same amount.

**When moving** notes or clips, `#moving` describes range,
position and distance. From it the timeline draws:
* prominent bar and beat lines,
* the snap grid in the track,
* the new range in the ruler,
* a position label – additionally as the attribute `data-drag-info` on the element,
  for tests.

The library selects voices as a list (Ctrl+click, "All voices" checkbox).
`library_play` and `library_to_track` take pairs (part, voice) and create
one track per voice.

**Context menu** (`ui/src/ctxmenu.ts`): depending on the target, a right-click
builds a list of entries, subheadings and rows with radio buttons (grid
1/4 · 1/8 · 1/16 · view grid). Clicking an unselected note selects it first;
Esc, clicking elsewhere, the mouse wheel or switching windows closes the menu.
Entries carry `data-act` (tests, context help).

**"♪ → Notes" button** on audio clips: drawn onto the canvas; the position of
each button is collected while drawing (`#noteButtons`) and checked first on a
press. `noteButtonRect(clipId)` returns it in window coordinates
(for tests).

**What Delete removes:** selected notes; otherwise the time range, if it was
selected last (`rangeFocus` in `store.ts`; every new selection resets it, and
selecting a range clears the note selection) or nothing else is selected;
otherwise the clip or track.

**Dragged-in audio files** (`ui/src/filedrop.ts`): the timeline translates
a window position into a target (`dropTargetAt`: track or new track, beat
snapped to the clip grid) and draws it while dragging (line, label, also as
`data-drop-info`).

**Only swap icons in buttons when they change.** A redraw on press
(e.g. because the track gets selected at that moment) must not replace the
element under the mouse. Otherwise the browser delivers no `click` – the first
click would be lost.

## Track editing (`klang_core::edit`, `crates/klang-app/src/convert.rs`)

**Deleting a time range and closing the gap.** `edit::delete_range` plans the
deletion of `[start, end)` as a time mapping `collapse`: everything up to
`start` stays, everything inside the range falls onto `start`, everything after
it moves forward by the length. Clips and notes are converted with the same
mapping – clips entirely inside the range disappear, clips after it only get a
new start, notes across an edge get shorter (length < 1/128 beat is dropped).
* Audio clips: the core only computes which parts of the source (seconds,
  via `audio_beats_per_sec`: source tempo with warp, otherwise project tempo)
  remain (`AudioKeep`). The caller does the cutting (`AppState::delete_range`):
  it concatenates the parts as a **new file** in the AssetPool (3 ms fade at
  each cut edge) and replaces the clip (same ID) via `removeClip` +
  `addClip`. The old file stays in the pool – undo points back to it;
  only files in use are saved.
* Everything goes into one `batch` command → one undo step; afterwards
  the app clears the selection. Without closing the gap (leaving a hole) only
  part of this would be needed – deliberately not offered, see README.

**Quantize to the grid.** `edit::quantize_notes` computes in project time
(clip start + note start), so that clips that begin at an offset still land on
the beat. The start goes to the nearest grid point (never before the clip
start); with lengths, the end too (at least one grid step). Two notes of the
same pitch on the same start merge (the longer one stays). The function returns
the new indices of the edited notes so that the UI keeps the selection. The UI
(`quantize_notes`) and the agent use the same implementation. If nothing would
change, `AppState::quantize_notes` executes nothing (no empty undo step) and
returns `changed: false` – the UI says so instead of seeming to do nothing.
The same menu sets lengths: "Length" (1/1 … 1/16) and "Longer / shorter"
(½×, 1½×, 2×) – `setSelectedNoteLengths` / `scaleSelectedNoteLengths` in
actions.ts, one `setClipNotes` (the clip grows by whole bars), starts stay.

**Recording → notes** (`AppState::audio_to_notes`): for each audio clip, one
note clip at the same position (length rounded to whole bars), in a new
instrument track directly below the audio track; the track's pitch shift is
taken into account.
* Melody: notes detected by the analysis, quantized to sixteenths; if the
  median lies below C (48), it becomes a bass track. `melody_to_track` (Clip
  panel, agent) goes through this. How each note was played comes along
  (`expression.rs`): its velocity (dynamics, accents), brightness +0.2 for an
  accent and +0.4 for a sforzato (a harder, brighter attack – no extra note
  property, so every instrument plays it), staccato at most half the way to
  the next note (1/32 resolution), legato up to the next note.
* Smoothing comes first (`klang_core::smooth`, before the grid – a fragment
  must not grow to a sixteenth of its own): pitch detection breaks a line into
  more notes than were played (a scoop or attack transient in front of a note,
  a few frames an octave off, vibrato swings over the split threshold, a voice
  break). Unusually short notes go into the neighbour they stick to (hardly a
  gap) – "short" is the smallest of three limits: a share of the piece's
  median note length, clamped to a share of the grid, and seconds (transients
  and vibrato last the same at any tempo), so a fast run of real sixteenths
  stays; an octave slip or a swing between two notes of one pitch may be a
  little longer. Consecutive notes of one pitch become one unless the second
  is struck anew – `AnalyzedNote::new_attack` (`expression::new_attacks`: a
  level dip in between, or an onset with a jump of the attack); where the
  recording says the note sounded through, a slightly wider gap is bridged. A
  note struck anew is never absorbed into the note before it (staccato stays).
  Isolated short notes much softer than their neighbours are removed. The
  merged note keeps the main note's pitch and the attack (velocity, accent) of
  where it starts; its articulation is that of its last part. Strength off /
  light / medium (default) / strong: `smooth` of `audio_to_notes` and
  `create_melody_track`; the UI keeps the choice in localStorage (gear menu,
  analysis window). `smooth_notes` smooths the notes of a clip afterwards
  (selection or all; chords, unselected notes and drum tracks stay; without a
  recording behind them a clearly louder or brighter note counts as struck
  anew) – one undo step, none if nothing changes.
* Rhythm (`klang_dsp::hits`): for each hit found by the analysis, it measures
  what is **added** in the low (< 150 Hz), mid and high (> 5 kHz) band compared
  with the equally long stretch before it – so a decaying kick drum does not
  color the next hi-hat. Lots of lows = kick drum, lots of highs without lows
  = hi-hat, otherwise snare. A kick drum with as many highs as the recording's
  other hi-hats gets the hi-hat added. Because kick drums get lost next to loud
  cymbals in the broadband flux of the general onset detection, `low_onsets`
  additionally looks for energy jumps (≥ 6 dB in 20 ms) in the low band. The
  grid is sixteenths, keeping the loudest hit per drum and step.

**Several voices at once** (`klang_dsp::poly`, `crates/klang-app/src/voices.rs`)
– a second analysis mode next to the single line (which stays as it is),
carried over from the LED light organ's analysis (its slow path: HPSS,
candidate lists with strengths, Viterbi) and taken further to several voices:

* `PolyStream`: STFT (≈ 90 ms Hann window, 1/8 hop, amplitude-normalized) →
  HPSS (median over ≈ 380 ms of time keeps held tones, over 17 bins of
  frequency keeps hits; soft Wiener mask; above 800 Hz only bins standing above
  the local floor count, against snare noise) → whitening in third-octave bands
  (lift capped at 10× the loudest band's floor, so empty bands don't blow
  leakage up into evidence) → per frame several pitches by iterative harmonic
  subtraction (Klapuri: salience on a fifth-semitone grid summing 16 partials
  with weights (f0+27)/(h·f0+320); the strongest is taken, its partials are
  subtracted – only the smooth share where a partial stands far above its
  neighbours, so a note hidden in another's partial survives; one more while
  the accumulated salience / count^0.3 grows). Rejected per frame: a pitch
  already found (its residue), a weak pitch on a partial of a stronger one, a
  low pitch without two strong partials among its first four (a kick is a
  falling sine, a two-thirds subharmonic lacks its first partials), and a pitch
  with even but hardly odd partials is moved an octave up. The same code runs
  offline and live with bounded memory, ≈ 0.2 s behind; 26× real time natively.
* `track_notes`: per MIDI pitch a two-state HMM (sounding/silent) decoded with
  Viterbi (emission: a sigmoid of the salience relative to a clearly sounding
  note); gaps up to 0.2 s without an onset are bridged (a beating partial);
  an onset with a rise of that pitch's amplitude after a dip splits a note.
  Dropped: short weak notes, short notes far off the tuning or with a wandering
  pitch (a filter sweep), shadows (much weaker, within a note an octave,
  twelfth or two octaves above, without a fundamental of their own) and
  hand-overs (a note starting without an onset in the series below another one
  and outlasting it – its low part, e.g. a bass synth's sub-oscillator, extends
  the note above).
* `voice_count`: the polyphony 90 % of the sounding time stays within (max 6);
  `assign_voices`: notes starting together go to the free voices top to bottom
  by an order-preserving matching with the smallest leaps (voices start at the
  register quantiles); extra notes join the nearest voice as a chord.
* `voices.rs`: `analyze_voices` (cached per recording; voices "auto" or 1–6),
  `audio_to_voices` – one instrument track per voice below the recording (the
  highest first; a low lowest voice becomes a bass track), each voice smoothed
  and snapped to sixteenths, one undo step; `LiveVoices` gets the samples of the
  single-line live analysis and its onsets, a note settles once it ended 0.6 s
  before the newest frame (frames before every open note are dropped).
  Commands: `analyze_voices`, `record_live_voices`, `record_start {mode,
  voices}`, `audio_to_notes`/`create_melody_track` with `mode: "poly"`; MCP
  `analyze_clip`/`audio_to_notes` with `mode`/`voices`. UI: `ui/src/voices.ts`
  (mode and count in localStorage), `components/voicesanalysis.ts`, the live
  view in `liveanalysis.ts`.
* Measured (Rust tests): a three-voice chorale on Klangwelt's own instruments
  comes back 3 voices, ≥ 75 % of each voice's notes with the right pitch and
  onset, every found note in the right voice; bass + melody, a chord, drums
  under a bass line. Known limits: a note that is exactly a partial of a louder
  one (a fifth or third over the bass) can hide for a while; a bass synth's
  sub-oscillator may leave the octave below as a note.

## Importing audio files (`crates/klang-app/src/audiofile.rs`, `ui/src/filedrop.ts`)

* **Decoders without third-party libraries** (except libopus, which is built
  for export anyway). The format is detected from the content: `RIFF/WAVE`,
  `FORM/AIFF|AIFC`, `fLaC` (also behind an ID3 tag), `OggS` with
  `OpusHead`. WAV: PCM 8–32 bit, floating point 32/64, WAVE_FORMAT_EXTENSIBLE;
  truncated data chunks are tolerated. AIFF: 80-bit sample rate, PCM
  big endian, `sowt`, `fl32`/`fl64`. FLAC: STREAMINFO, frame headers with all
  block sizes/rates, constant/verbatim/fixed/LPC subframes with wasted
  bits, Rice partitions with escape, all stereo modes; a damaged frame
  is skipped (search for the next sync code). Opus: in-house
  Ogg reader (first logical stream), pre-skip and output gain from
  OpusHead, length from the last granule position.
* Detected and rejected with a reason: MP3 (frame sync word, ID3), AAC/M4A
  (`ftyp`, ADTS), Ogg Vorbis, FLAC in Ogg, WMA (ASF GUID), compressed WAVs.
* `AppState::import_audio` creates one file in the AssetPool and one clip per
  file (warp off = original tempo) – all in one `batch`. Read errors of
  individual files come back as a list; only if no file was readable is the
  whole operation an error.
* **Dragging:** Tauri reports `tauri://drag-enter` (paths, position),
  `tauri://drag-over` (position), `tauri://drag-drop` and `tauri://drag-leave`;
  the positions are physical pixels (`bridge.ts` divides by
  `devicePixelRatio`). `filedrop.ts` accepts audio files, the library
  (`library.ts`) MusicXML and folders – both listen to the same event.
  Without a suitable target, the message says what belongs where.

## Export (`crates/klang-app/src/export.rs`, `crates/klang-app/src/flac.rs`, `crates/klang-opus`)

* **Rendering:** `AppState::export_source` returns the project, the selected
  range and a *fork* of the AssetPool (sounds shared, separate
  render cache) – the export evicts nothing that playback currently
  needs. `klang_engine::render_offline` runs the same `Renderer` as
  the real-time engine block by block (live voices, mixing, reverb, soft
  limiter) – so offline it sounds exactly like during playback. Always 48 kHz.
* **Length:** the selected range exactly; otherwise up to the last clip, plus
  the tail until it drops below −80 dB (at most one bar + 6 s).
* **WAV:** 44-byte header, 24 bit or 16 bit with triangular dither.
* **FLAC:** blocks of 4096 frames; per channel the shortest of constant,
  raw or fixed predictor (order 0–4) with Rice partitions
  (order up to 8, parameter estimated from the sums, escape for outliers);
  per block the best stereo decomposition (L/R, L/S, R/S, M/S). STREAMINFO with
  MD5 (in-house implementation), VORBIS_COMMENT with title. A verification
  decoder in the tests reads everything back bit-exactly.
* **Opus:** `crates/klang-opus` builds libopus 1.5 (sources in `opus/`,
  file list from its `*_sources.mk`) with the `cc` crate – floating point,
  without CMake, without SIMD and neural networks. On top of that, an in-house
  Ogg container following RFC 7845: OpusHead (pre-skip = encoder lookahead),
  OpusTags, pages with CRC-32, granule of the last page = pre-skip + length, so
  that players play exactly up to the last sample. 20 ms packets, VBR,
  complexity 10, signal "music". In the browser the same libopus, compiled to
  WebAssembly with clang (without libc; details in
  [WEB.md](WEB.md#libopus-in-the-browser)).
* **Stems:** for each audible track, a sub-project with only that track – same
  start, same length as the mix.
* **MIDI:** type 1, 480 PPQ; conductor track (name, tempo, time signature),
  then for each instrument track its name, GM program and notes (track pitch
  shift included, notes truncated at the clip end).
* e2e (`tests/e2e/export.test.mjs`) checks the files themselves and has the
  browser's decoder open FLAC and Opus – an independent cross-check.

## Audio devices (`crates/klang-engine`, `AppState::set_audio_device`)

Output and input device can be chosen while running – in the top bar
(speaker chip, microphone button), via Tauri (`audio_devices`,
`audio_set_device`) and via MCP (`audio_devices`, `set_audio_device`).
* **Devices** are known to cpal only by name; that is what Klangwelt stores.
  `None` means system default. Listing and opening run in the engine thread
  (`Control::Devices`, `SetOutput`, `SetInput`) – all cpal streams live there
  anyway, because they are not `Send`.
* **Switching output** rebuilds the stream: open the new device (with a
  fresh callback and fresh ring buffers), stop the old stream, give the new
  callback the state of the old one, start playing. The engine thread keeps
  track of the state in a `Mirror`: it sees every message to the callback
  (tempo, metronome, loop, stop point, arrangement). Position and
  "playing" come from the atomics; the position is converted to the new
  sample rate, so it stays the same in beats. A running preview ends.
* **Different sample rate:** the arrangement is rendered for one rate; the
  `Mirror` only passes it on if the rate is the same. `set_audio_device` then
  calls `sync_engine()`; the render keys contain the rate, so everything is
  re-rendered for the new device. `EngineInfo` (device, rate, choice) is
  maintained by the engine thread behind a `Mutex`; the rate that goes with the
  position is additionally kept in the atomic `Shared::sample_rate`.
* If the new device does not play, the engine returns to the previous one.
  Switching is blocked during a recording. The input device is only opened at
  the next recording start (`InputCapture::start`).
* **Remembered** in `einstellungen.json` (`ausgabegeraet`, `eingabegeraet`;
  `null` = system default). At startup (`AppState::apply_audio_settings`, in
  `setup` before the first snapshot) a remembered device is only used
  if it is connected. Otherwise the system default stays,
  `engine.outputNotice`/`inputNotice` in the snapshot explain why, and the
  UI briefly reports it at startup. The choice stays remembered: if the
  device is plugged in again at the next start, it applies again.
* e2e: `tests/e2e/audiogeraete.test.mjs` (menus, choice during playback,
  restart, missing device, MCP); the mock backend (`ui/src/mock.ts`) supplies
  sample devices for the browser preview.

## Tests

* **Rust:** `cargo test --workspace` tests core, DSP, engine (loop,
  preview), music theory and library.
* **UI, pure:** `tests/unit/*.test.mjs` tests modules from `ui/dist` without
  a DOM, using `node:test`.
* **End to end:** `tests/e2e/*.test.mjs` tests the real app.
  * `harness.mjs` starts it in isolation for each file: temp folders for
    `KLANGWELT_BIBLIOTHEK` and the WebView2 profile, free ports for CDP and
    MCP. Then it connects via the Chrome DevTools Protocol.
  * Temp folders (`tests/tempdirs.mjs`, shared by both harnesses): `close()`
    ends the app or Edge with its whole process tree and removes the folder,
    retrying and killing processes that still name it. Each harness first sweeps
    folders with its prefix that a killed run left behind (unchanged for three
    hours, named by no running process).
  * In the window it provides `T`: `store.js`/`pianoroll.js` of the same
    module instance (dynamic `import`), `waitFor`, `$`.
  * It sends real mouse and keyboard events (`Input.dispatch*`) with
    modifiers, and JSON-RPC to the MCP server.
  * `noteGeo` computes screen coordinates from the app's geometry functions,
    so that tests do not depend on pixels.
  * Every file ends with "no errors in the window" (exceptions and
    `console.error`).
  * **Background:** The main window starts invisible and unfocused
    (`visible`/`focus: false` in `tauri.conf.json`). `setup` normally shows it
    and brings it to the front.
    * With `KLANGWELT_HINTERGRUND=1`, `setup` places it off-screen,
      without a taskbar entry, and shows it with `SW_SHOWNOACTIVATE`.
    * `open_project` then does not bring it to the front either.
    * So that WebView2 still paints, the test harness disables occlusion
      detection and background throttling
      (browser switches).
  * No third-party packages – Node ships with a test runner and WebSocket.
  * Dropped files: `audioimport.test.mjs` writes WAV files (sung
    melody, drum bar; `audiofiles.mjs`) and fires the same
    Tauri events as the operating system (`tauri://drag-enter` …
    `tauri://drag-drop` via `event.emit`).
* **Browser version:** `tests/web/*.test.mjs` (same harness, `tests/web/harness.mjs`):
  static server for `ui/dist-web` and headless Edge, muted
  (`--mute-audio`), with its own profile – see [WEB.md](WEB.md#tests).
* **Desktop performance:** `tests/perf/desktop.mjs` measures commands over the
  real IPC (medians), for comparison before and after reworking the core.

## Languages (i18n)

The app speaks English, German, French, Italian, Spanish, Dutch and Polish.

* **Keys are the English texts in the code.** `t("Save")` returns the text in
  the current language. Placeholders: `t("Track {name}", { name })`. Plurals:
  `plural(n, "one note", "{n} notes")` – the key is the plural form, `{n}` is
  always set, and a dictionary entry may be an object with the forms of
  `Intl.PluralRules` (`{ one, few, many, other }`, e.g. for Polish). `tk("…")`
  marks texts in tables as keys; they are translated when shown, with
  `t(value)`.
* **Identifiers that are shown** – preset names, envelope names, facet values
  of the score index, rhythm genres … – are marked with `tid("…")` / `tid!("…")`.
  Their value never changes, because it is persisted (projects, saved sounds,
  the index on disk), compared, or sent back by the UI or the agent; for
  historical reasons these values are German. Every dictionary except German
  translates them for display, so `i18n/en.ts` contains only identifiers.
* **`ui/src/i18n.ts`:** language list (`LANGUAGES`), detection (first entry of
  `navigator.languages` that is supported, otherwise English), the remembered
  choice (`localStorage["klangwelt.language"]`; only an explicit choice is
  stored, not the detected language), `t`, `plural`, `tk`, `tid`. Fallback
  chain: chosen language → English → the key itself.
* **Start order:** `main.ts` awaits `initI18n()` (loads only the chosen
  dictionary, plus English as fallback – not for German, whose identifiers are
  German already – with a dynamic `import()`), hands the dictionary to the core
  (`set_language`) and only then imports `app.ts`. So every module may call
  `t()` at load time, also in module-level tables, and the core already answers
  in that language while the panels are built. `document.documentElement.lang`
  follows the language. A `load` listener added during the app's start may never
  fire (the event is over by then).
* **Before the UI starts** the core has no dictionary: messages it creates at
  that moment and stores (desktop: the one-time library migration notice, an
  MCP port error) stay English. Notices that are built when they are read
  (missing audio device, engine errors) follow the language.
* **Dictionaries:** `ui/src/i18n/<code>.ts`, one object per language. The UI
  owns them for the core as well: at start it sends the merged dictionary
  (flat, plural forms as `key\u001fone` …) to the core with the command
  `set_language` (same command table on desktop and in the browser).
* **Core:** crate `klang-i18n` – `tr!("Track {id} not found", id = id)`,
  `trn!(n, "one bar", "{n} bars")`, `tk!("…")`/`tid!("…")` + `translate(…)`.
  A global dictionary, set by `set_language`; without one (Rust tests, command
  line) everything is English. Error messages, undo labels, chord/key names,
  explanations and notices go through it. Tool descriptions for the agent
  (`agent.rs`) are not translated – they are read by the AI, not by the user.
* **UI code that compares texts from the core** compares with `t(key)` – the
  core uses the same dictionary, so both sides agree in every language.
  Better still, the core sends a stable field (e.g. `FugueSection.kind`,
  `SuggestResult.reindex`).
* **Note and chord names:** the core spells them the German way (B = B♭,
  H = B, Cis/Es, minor in lower case: "fis", "h°7"; keys like "a-Moll") – that
  is its data and input format (song chords, melody search, the agent). For
  display, `ui/src/spelling.ts` (names from the core's data) and
  `theory::display_name` (names inside the core's messages) convert: letters
  with ♯/♭ in English, French, Italian and Spanish, Dutch spelling in Dutch
  (B = B natural, Bes = B♭), unchanged in German and Polish. Names typed into
  the song's key and chords and the melody search go back to German
  (`keyInput`, `chordsInput`). The chord track is created as "Chords" in the
  chosen language; "Akkorde" (older projects) is recognised as well.
* **Switching** (settings menu, gear in the transport bar – one entry with the
  current language opens the list as a page of its own): store the choice
  and reload the UI. A reload is needed because every module translates while
  it loads, including tables and the panels' templates from the core. Before the
  reload, `switchLanguageKeepingProject` (`ui/src/autosave.ts`) saves the project
  like the autosave does. With autosave off, a project with a file goes into
  the recovery copy too, so its file stays untouched. It then notes the file in
  `sessionStorage["klangwelt.resume"]`, which also skips the `beforeunload`
  question. Desktop: the core keeps its state, undo included (only labels
  created earlier, e.g. old undo steps, stay in the previous language).
  Browser: the core lives in the web worker and is restarted; at start
  `resumeProject` opens the recovery copy or the noted file again.
* **Key list:** `ui/scripts/i18n-keys.mjs` reads every `t`/`plural`/`tk`/`tid`
  call in `ui/src` and every `tr!`/`trn!`/`tk!`/`tid!` in `crates/` (keys must
  be string literals). `--missing=fr --out=todo.json` lists what a language
  lacks, `--merge=fr --from=done.json` writes translations into
  `ui/src/i18n/fr.ts`; `--root=../klangwelt-desktop/app/src` adds the desktop
  shell's keys. `tests/unit/i18n.test.mjs` fails if a dictionary lacks a key or
  uses a placeholder the call doesn't pass.
* **Adding a language:** an entry in `LANGUAGES` and a flag in `ui/src/flags.ts`
  (inline SVG, 3:2 – emoji flags show up as letters on Windows), then
  `--missing=xx`, translate, `--merge=xx` – and a branch in `klang-i18n`'s
  `category` if its plural rules differ from English.
* **Tests:** Rust tests run without a dictionary and assert English texts. The
  browser and desktop test harnesses start the browser/WebView with
  `--accept-lang=de-DE,de`, so the end-to-end tests see the German UI they
  were written for; `tests/web/i18n.test.mjs` covers detection, switching,
  reloading and the core's messages.

## Context help and intro tour

* **`ui/src/help.ts`:** directory of `[selector, topic]`. For an element, the
  entry that matches the element or its nearest ancestor applies (the
  deepest wins; with several on the same element, the first). A topic
  can be a function that chooses by mouse position – that is how the
  timeline tells ruler and tracks apart on the same canvas. Elements without a
  distinguishing class carry `data-help="…"`. A deeper tooltip without its
  own entry appears above the text of the surrounding panel.
* **`components/help.ts`** (`<kw-help>`, dock panel "hilfe"): tracks
  `pointermove` (capture, once per frame) only while the panel is visible
  and not pinned, and never over itself. F1 hooks into the
  capture phase on `window`, so that fields that intercept keys do not
  swallow it.
* **Dock:** `PanelDef.startClosed` keeps a new panel closed in saved
  layouts; `PanelDef.float` opens it as a floating panel if it has no
  remembered place. `emphasize(id)` temporarily gives a stack at least
  62% of its split (tour) – what gets saved is still the actual sizes.
* **`components/tour.ts`:** steps with panel, target and sticky notes. The hole
  is a frame with a huge shadow; first the sticky notes are placed
  (avoiding each other), then the large note looks for the first position
  without overlap (beside, below, above, inside the target, center). Panel
  requests are batched by the signal system – so when restoring, they happen
  one after the other. In an empty project the tour loads the demo; steps have
  `prepare` (selection, analysis, playback position – before showing, aborted
  if the user has paged on in the meantime) and `after` (selection lists in the
  visible panel, help text). At the end it takes the demo back via undo – only
  if the last step is still called "Load demo".

## UI: dock system

`ui/src/dock.ts` is a standalone dock system (without app knowledge);
`ui/src/layout.ts` registers Klangwelt's panels and defines the
default layout.

* **Layout = tree:** splits (`split`, row/column, size fractions) and
  stacks (`stack`, tab groups), plus floating panels. After every change
  the tree is normalized (empty stacks removed, single children pulled up,
  splits in the same direction merged) and saved as JSON in `localStorage`
  (`klangwelt.dock.v1`, validated on load).
* **Contents are preserved:** every panel is created once
  (`<kw-panel tab="…">` or tracks + timeline) and only moved when the layout
  changes; switching tabs only toggles visibility.
* **Dragging:** target cross in the panel under the pointer, edge markers,
  insertion marker in tab bars, otherwise floating. A preview rectangle shows
  the result.
* **Close/open:** a closed panel remembers its tab neighbors, its neighbor
  and the side (or the edge or the floating position) and returns there.
* **Wiring:** `showPanel(id)` (store) brings a panel to the front – e.g.
  Analysis after recording, Agent via the agent button. `visiblePanels`
  says which panels are currently visible (unread dot on the Agent tab).
* Narrow panels: container queries switch Sound, Analysis and Library
  to one column and make the chat bubbles wider. The workspace (tracks +
  timeline) gets the class `narrow` at 600 px or less (ResizeObserver in
  layout.ts – not a container query, which would also become the frame of the
  fixed-position menus inside it): slim track headers that unfold over the
  timeline.
* **Small screens:** if the workspace is narrower than 900 px or lower than
  500 px *and* the layout's minimum sizes don't fit, the dock shows a compact
  view without touching the saved layout: the main panel (tracks) above and
  every other open panel as a tab below, with a divider (`sheet`, from 500 px
  height), otherwise all panels as tabs (`single`). Tabs there only switch,
  the tab bar scrolls sideways. `setFreeLayout(true)` (Windows menu "Dock
  windows freely") shows the arranged layout anyway; it and the divider are
  kept in `klangwelt.dock.v1.compact`. `#dock[data-mode]` names the view.
* **Toolbar:** `<kw-transport>` measures itself and takes the first of
  eleven steps (classes `fit-1` … `fit-11`) at which nothing sticks out:
  labels go first, then controls move into "⋯", Save into the File menu
  (Export is only there anyway, beside Ctrl+E); the gear always stays. The
  project name keeps up to 240 px while the first two steps can still make
  room (logo text, level meter, device name, agent status).
* **Touch:** in the timeline one finger works like the mouse (on an empty spot
  it moves the view), two fingers pan and zoom, a long press opens the context
  menu (in the ruler it marks a range), a double tap is a double-click. A swipe
  on the track headers scrolls them, dragging along the keys shifts the pitch
  range, a tap shows the help for what was tapped. With `(pointer: coarse)`
  everything to tap is at least about 40 px.
* **Interface size** (gear menu → Display, 40–200 %, `ui/src/uiprefs.ts`): page zoom,
  never CSS `zoom` or a transform – those would put pointer events, element boxes
  and canvas sizes into different coordinate systems and break every hit test.
  Desktop: the webview's zoom (`ui_scale_set` in klangwelt-desktop lib.rs), kept in
  the shell's settings file and applied before the window shows. Browser on phones
  and tablets: the viewport meta, a layout width of device width / scale at an
  initial scale of `scale` (`ui/src/web/viewport.ts`); never a layout narrower than
  300 px, so upright phones top out at about 130 %. Desktop browsers ignore the
  viewport meta; the slider is off there and points to the browser's own zoom.
  CSS `zoom` on `<html>` was measured for desktop browsers (Edge 158, standardized
  zoom) and doesn't hold: `getBoundingClientRect`, `clientX` and `offsetX` come in
  zoomed pixels, `clientWidth`/`offsetWidth` and every `style.left` in unzoomed ones,
  and `100vw`/`100dvh` scale with the zoom. At 70 % / 130 % the app filled 630 / 1170
  of 900 px, a double-click in the piano roll set D4 on beat 1 / F♯4 on beat 3
  instead of E4 on beat 2, context menus opened 100–200 px from the pointer and the
  canvases drew at 0.77 px per pixel at 130 %. Making it work would mean converting
  coordinates at every canvas, popup and viewport unit – and in every future one.
  `ui/src/boot.ts` (a classic script in `<head>`) applies size and spacing before
  the first layout.
* **Spacing** (tight, normal, airy): CSS custom properties under
  `html[data-density]` (margins and gutters of the dock, tab bars, toolbar, panel
  padding); the dock reads `--dk-gutter` and `--dk-inset` for its minimum sizes.
* **Installed app:** the manifest asks for `display: fullscreen` (Android hides status
  and navigation bar; iOS and desktop fall back to a window of their own); `#app`
  pads all four `env(safe-area-inset-*)`. Android picks up a changed manifest only
  with its periodic update check – removing and installing again applies it at once.

## Project files

* `crates/klang-app/src/project.rs`: `save` / `load` for `*.klangwelt` (ZIP via the
  `zip` crate). `projekt.json` holds `{format: "klangwelt-projekt", version: 1,
  project, assets}`; `audio/<asset-id>.wav` contains only the recordings that
  a clip still uses (in-house WAV reader/writer: float32 or PCM16,
  multichannel is averaged down to mono). Audio is stored uncompressed, JSON
  compressed. Writing goes to `*.teil`, then `sync_all` and a rename.
* `AppState` remembers `project_file` and a hash of the project JSON at the
  last save/open; `dirty` in the snapshot is the comparison with it. Undo
  therefore stays honest: undoing back to the saved state removes the
  dot again.
* Opening replaces the asset pool (`AssetPool::replace_all`, waveforms and
  analyses are recomputed) and restores the change history saved in the file
  (`historie.json`); a file without one starts a fresh history.
* Closing: `on_window_event(CloseRequested)` prevents closing when there are
  unsaved changes and sends `close-requested` to the UI;
  the UI asks and calls `app_close` (sets `force_close`, quits the app).
* **Autosave** (`ui/src/autosave.ts`, `crates/klang-app/src/autosave.rs`): a
  timer in the UI (gear menu: off, 1/2/5/10 minutes; one minute by default;
  `localStorage["klangwelt.autosave"]` in seconds) calls `project_autosave`.
  It waits while playing or recording and during the intro tour, and saves
  right after. Changes of a project with a file go into that file through
  `save_project` (the same atomic write as Save, serialized with it by
  `autosave::writing()`), so the dot means "not yet in the file". A project
  without a file goes into the **recovery copy** `Wiederherstellung.klangwelt`
  next to the settings file (desktop: the app's local data folder, in tests
  under `KLANGWELT_BIBLIOTHEK`; browser: `/Klangwelt` in OPFS), written by
  `AppState::write_project` like Save, change history included. A small
  `Wiederherstellung.json` beside it holds the project's file and the hash at
  its last save, so the project comes back unsaved and with the same "dirty"
  state. An unchanged project isn't written again. Without changes, or after
  Save, Open, New or a normal close (desktop shell: `clear_recovery`), the copy
  is removed. At start, if the core is empty, `project_recover` opens a
  leftover copy (crash, closed tab) with a notice. With autosave on, a project
  with a file is saved without asking before New, Open or closing. Projects
  without a name are still asked about.
* Dialogs (`ui/src/components/fileops.ts`, `modal()` in `dom.ts`) are custom
  HTML dialogs, not system dialogs, and therefore need no dialog plugin.

## Change history (`klang_core::history`, `Session`, `ui/src/components/history.ts`)

* Every content change is a **node in a tree** (`History`): the command that led
  there (`forward`, with the IDs of new tracks and clips assigned beforehand, so it
  replays identically), the way back (`inverse`), time, label, the project's key
  figures afterwards (`Metrics`: notes, tracks, clips, length, tempo, time
  signature, pitch classes for the key) and where it changed something (`Scope`:
  tracks with their names, beat range, notes added/removed – from comparing the
  touched tracks before and after, `diff::diff_track`).
* Undo goes to the parent, redo along the active variant. Editing after an undo
  starts a new branch; the old steps stay. `Session::goto` walks from any step to
  any other (back to the common ancestor, then forward).
* **Checkpoints** name a node. **Variants** are named branches: `head` is their
  newest step, the active variant's head moves with every new step. Jumping onto
  an abandoned branch makes it a variant of its own, so nothing is unreachable.
  Deleting a variant removes the steps only it has.
* Control gestures merge into the open step only while nothing else happened
  (no navigation, no checkpoint on it). The agent's `batch` uses `mark` /
  `squash` / `rollback` on the same tree.
* Limit 1000 nodes: abandoned leaves go first (oldest first), then the oldest
  steps, as long as no checkpoint or variant depends on them.
* **In the file** (`historie.json` next to `projekt.json`, compact JSON,
  deflated): the oldest state kept as a whole project plus, per step, only the
  command that led there. Loading replays the tree depth first, rebuilds the way
  back, key figures and scope, and checks that it ends exactly at the saved
  project – otherwise the history is dropped and the project opens with a fresh
  one. Recordings that only earlier states use are saved too, so undo finds them
  after opening.
* The table (`klang-app/src/history.rs`, `history_view`) shows the active
  variant's line: labels (root labels and "Main version" are stored as
  translation keys and translated when shown), "where" in words, key figures,
  the key estimated with `klang_music::theory`, checkpoints and the branches that
  leave the line. The window fetches it only while it is visible, after every
  new snapshot.
* **Combining variants** (`klang_core::merge`, `ui/src/components/historymerge.ts`)
  is a three-way merge against the variants' common origin
  (`Session::merge_sources`: the newest step all heads share):
  * Per track (matched by ID; new tracks by ID, name and kind – the same new ID
    for different tracks becomes `12@3`) the content ranges each variant changed
    (`diff::diff_track`), rounded out to whole bars of the origin. Where the set
    of variants that changed something is the same, that is one segment. Several
    variants in a segment are a conflict only if their content there differs
    (`diff::same_content_in`).
  * The track itself (sound, mix, name, whether it exists) is a decision of its
    own; removing a track is not a change of its bars. Removed in one variant
    and edited in another is a conflict. Tempo and time signature: one more decision.
  * Defaults: the only variant that changed something; conflicts need a choice
    (`combine` refuses them, `preview` takes the base if it changed it).
  * The result is put together from clip pieces: each segment from its chosen
    version, the rest from the origin; pieces of the same clip that touch are
    joined again (exact numbers when a clip stays whole), duplicate IDs get fresh
    ones. Track order: the base's, other tracks after their neighbour.
  * `commands_between` turns the base's project into the result (changed tracks
    replaced, order set at the end); `Session::add_combined` starts a new variant
    at the base's newest step with that one batch – undo goes back to the base.
  * Listening plays the result through the engine (`build_arrangement` of the
    combined project, stop point at its end) without touching the session; any
    edit or "Stop" syncs the engine with the project again.

## The four areas

### a) Multitrack, tempo, pitch, sync
* Positions and lengths in **beats**, not seconds → a tempo change
  shifts everything consistently.
* Audio clips have a **source tempo**. With `warp` they are stretched to
  the project tempo via WSOLA – so rhythms of different tracks run in sync
  (demo: 96 BPM and 128 BPM both run at 110 BPM).
* "Detect tempo" estimates the source tempo via onset autocorrelation.
* Pitch per track in semitones (stretching + resampling, tempo stays).

### Note view (piano roll)
* Stored per track (`Track.view`: `compact` | `notes`). Switching is a
  pure view change and deliberately creates no undo step.
* Editing via **one** command: `setClipNotes` replaces a clip's note list
  (sorted, validated, undoable). During a mouse gesture, drawing happens
  only locally; only on release does a command go to the core – this keeps
  the undo history clean, and the engine renders only once.
* `ui/src/pianoroll.ts` holds the geometry, the visible pitch range per track
  and the note selection; track headers (keyboard) and timeline share this state.
* When placing and moving, the note is played via the engine's preview voice
  (`preview_note`).
* Pitch axis: setting `highOnTop` (gear icon; default: low notes on top like
  a rotated keyboard). All conversions go through `pitchOfLane`,
  `laneOf`/`laneY`, `pitchAt`, `pitchDelta` and `wheelPitchStep` in
  `ui/src/pianoroll.ts`; keyboard, timeline, analysis and library redraw
  when it changes. Per track
  a `PitchView` (lowest note + number of semitones); the lane height follows
  from it. On first display the range is fitted to the content (also kick drum
  to snare); after that it stays stable – until drums switch between drum
  kit and pitch (`drumMode`), which fits it again.
* Audio in the note view: melody notes (YIN, from 40 Hz), hits with a
  pitch (`klang_dsp::pitch::hit_pitches`: per onset a 1.2 kHz low-pass,
  YIN down to 28 Hz, energy-weighted median) and unpitched hits in the
  rhythm strip. Short notes that coincide with a hit are
  only shown as a hit.

### Expression of individual notes
* `klang_core::Note` carries `velocity`, `vibrato` (semitones 0–1), `brightness`
  (−1…+1), `bend` (−12…+12 semitones of slide-in) and, for drums, `tune`
  (−24…+24 semitones); neutral values are omitted from the JSON. `setClipNotes`
  checks the limits.
* `klang_dsp::synth::NoteSpec::pitch_offset(t)` returns the pitch curve
  (slide-in with a soft landing, 5.5 Hz vibrato with delayed onset).
  The plucker reads its delay line with a variable length
  (buffer sized for the lowest note), the bass modulates the oscillator frequency;
  brightness shifts the loop filter or the low-pass respectively, and for drums
  the click, sharpness and sheen. Velocity also makes the sound harder
  (excitation or filter envelope respectively).
* UI: `ui/src/expression.ts` (ranges, labels,
  expression marks), expression lane and Alt gestures in the timeline,
  expression marks and controls in the Clip panel. Gestures are drawn locally
  and committed on release as one `setClipNotes` (or a `batch` across several
  clips).

### b) Recording and cleanup
1. Microphone → ring buffer → the engine thread collects the samples.
2. YIN pitch curve, spectral-flux onsets.
3. Segmentation into notes (median smoothing, splitting at jumps/onsets).
4. Key (Krumhansl-Kessler); out-of-scale notes that were sung imprecisely
   are pulled onto the scale.
   How the notes were played (`expression.rs`, from the frames' RMS):
   * Dynamics: velocity from the body level (median after the first 80 ms),
     relative to the recording – the median note is mf (80), 3.4 per dB, so
     microphone gain doesn't matter.
   * Accent / sforzato: the attack (−30 … +80 ms) stands out against the
     median attack of up to four notes on *each* side (4.5 dB accent, 9 dB
     sforzato; 6 dB plus a drop after the attack 5 dB beyond the recording's
     usual one = sfp). Requiring both sides keeps a subito forte from counting;
     at the edges the whole recording is the other side. An accent lifts the
     velocity 18 above the surrounding dynamics, a sforzato 32.
   * Articulation: legato = at most 35 ms to the next note and the level stays
     within 10 dB in between (the frames smear short breaks, the level shows
     them); staccato = at most 60 % of the way to the next note, at least
     60 ms of silence and short (0.6 beats, or 0.3 s without a tempo).
5. "Melody → instrument track" or "♪ → Notes": quantization to
   sixteenths; "Convert to rhythm track": hits as drum notes
   (see "Track editing").

**Live analysis while recording** (`analysis::LiveAnalysis`): the same steps,
measured as the samples come in, so the Analysis window can show them while
recording.
* Both engines copy the recording's samples into a tap (`Engine::set_input_tap`;
  desktop: the engine thread while draining the ring buffer, browser:
  `record_input`). `AppState::tick` (desktop: status thread, browser: worker
  timer) hands them to the live analysis – no extra thread, one place for both
  shells.
* `klang_dsp::tracker::Tracker` measures frame by frame with the building
  blocks of the finished analysis (`pitch::Yin`, `onset::Flux`,
  `onset::is_peak`), ~96 pitch frames per second; it keeps only the samples the
  next frames need.
* Notes are segmented again after the last silence on every update; notes
  before it are settled. Key after six notes; tempo from the last 20 s once
  there are six onsets in them, shown as the median of the last three
  estimates (twice a second), so a single octave error doesn't show.
* The UI polls `record_live` with a cursor (take, curve points, settled notes,
  onsets) and gets only what is new. `StatusDto::live_analysis` says when to
  show it (not for the library's sing-to-search).
* Dynamics, accents and articulation are computed live as well (relative to the
  notes so far); the last eight settled notes are sent again each time, since
  their accents and articulation depend on the notes after them.
* After stopping, the finished analysis replaces the live view.
* Tests: `KLANGWELT_FAKE_MIC=<wav>` makes the desktop engine record from a
  file (`FakeInput`: in real time, looped); the browser tests use Chromium's
  `--use-file-for-fake-audio-capture`.

### c) Melody recognition and classification
* **Features:** interval (semitones) and duration ratio of consecutive
  notes → independent of key and tempo.
* **Index:** n-grams on three levels (exact / intervals only / contour only).
  Search: voting over (piece, offset), then fine scoring via alignment
  with tolerance for wrong notes.
* **Analysis (stage 1, heuristic):** main theme, countermelody, inner voice,
  accompaniment figure, ostinato, bass; authentic and half cadences; mood via
  valence/arousal.
* **Scaling to PDMX (~250,000 scores), next steps:**
  postings sorted + delta/varint-compressed, mapped in via mmap;
  index only melody-carrying voices; classification by a model
  (Rust: `burn`/`candle`), trained on heuristic and agent labels.
* Licenses: PDMX comes with license information per file – store it on
  import and show it in the results.

* **Libraries** (`app/src/libraries.rs`): a library is exactly one
  index file in `Indizes\` of the library folder; searching only happens in
  the active one (`AppState::library`). `bibliotheken.json` holds the list,
  contents (packs, folders/files, counts) and the active one; `startup` loads
  it in the background at startup (beforehand: `migrate` builds "Standard" from
  the old per-pack-folder indexes). New scores: `build_files_to` into a
  temporary file, then `merge_into` → `klang_music::diskindex::merge` into the
  library's other file (`X.kwix` ↔ `X.neu.kwix`); `install` puts it in place
  (active index swapped, old file deleted) – the search keeps running
  meanwhile.
* **Merging** (`diskindex::merge`): voice records and feature sequences are
  copied one after the other (numbers shifted), postings by merging the
  sorted key tables (only in the first source: bytes unchanged),
  features renumbered, chord statistics added (`ChordStats::absorb`,
  examples by place ÷ frequency). With `dedupe`, every score that an earlier
  source already has is dropped (`source_key`: PDMX by IPFS ID,
  otherwise by path). 1 GB + a small pack: a few seconds.
* **Library in the app** (`app/src/library.rs` – downloading/indexing –, `crates/klang-app/src/library.rs` – searching, opening, playing –, `crates/klang-music/src/library.rs`):
  `gather` collects files and folders (without duplicates, with the folders'
  genre/composer), `build_files_to` reads them in parallel (`std::thread::scope`)
  and reports progress, throttled, as the event `library-changed`. Search by text
  (title, composer, voice) or melody (note names/MIDI, or the notes of a
  clip); the detail view analyzes the score (`analyze_score`) and
  highlights the match.

* **Downloading** (`klang_music::fetch`, `app/src/library.rs`): the operating
  system's `curl` delivers PDMX `mxl.tar.gz` as a data stream → `flate2` (gzip) →
  `tar` → scores only, safe paths, `.teil` file + rename; existing
  files of the same size are skipped. Sample/selection packs stop after N
  files (start of the archive). Then `build_index_cancellable` runs in the same
  background thread; cancelling stops curl or the index threads respectively.
  `fetch::ResumingDownload` (for `mxl.tar.gz` and `PDMX.csv`) is the `Read`
  behind it: if curl does not end successfully (e.g. 18 "end of response", 28 too
  slow, 56 connection reset), it restarts after a short pause with
  `--continue-at <bytes read>`; if the server then does not deliver exactly this
  range (33) or returns a 4xx error, it gives up, likewise after five
  connections without a new byte. The stream reports the abort as
  `ConnectionAborted` (not `Interrupted` – `read_exact`/
  `read_to_end` treat that as "read again"); `extract_scores` turns it back into
  `Interrupted`. `KLANGWELT_PDMX_URL` redirects the download to a
  local server for tests (`tests/e2e/library-resume.test.mjs`).
* **Browsing** (`klang_music::facets`, `klang_music::pdmx`): during indexing,
  every score gets `ScoreFacets` (analysis without cadence search – 30,000
  pieces ≈ 20 s – plus genre/composer/difficulty from
  `pdmx-metadaten.tsv`). Index format `KWIX02` appends them as JSON
  (`KWIX01` stays readable, then without the tree). `tree_children(levels, path)`
  filters by the path and counts the values of the next level (fixed
  order for ordered levels, otherwise by count, remainder groups last);
  multi-valued levels count a score in every branch. The UI loads
  branches on expand (`library_tree`), the agent uses `browse_library`.
  `PDMX.csv` is filtered as a data stream with an in-house RFC 4180 reader
  and stops as soon as all of the library's own pieces have been found.
* **Jobs** (`app/src/library.rs`): the chain download → genre/composer →
  indexing → install writes its state to `klangwelt-auftrag.json` in the
  pack folder (`laden`, `metadaten`, `indizieren`, `abgebrochen`; plus the target
  library and pack). The folders of open jobs are additionally listed in
  `bibliothek-auftraege.txt` in the app data folder. `resume_pending` (after the
  library has loaded) continues open jobs at startup
  (`finish_pipeline`); interrupted downloads are only reported. After three
  failed attempts it gives up. `library::busy` holds up closing
  (`CloseRequested` → event `close-requested` with `{dirty, busy}`), and the
  UI asks.
* **Queue** (`app/src/library.rs`): `start_download` starts immediately
  if nothing is running; otherwise the pack is added as a `QueuedDownload` (pack,
  target library = the currently active one, folder, genre/composer) to the end of
  `LibStatus::queue` (`Started::Queued`). Anything already running or
  waiting is rejected (same library, `covers` – a larger PDMX pack covers smaller
  ones). `LibStatus::pipeline` stays set from the start until the end of
  installing (`PipelineGuard`, also when resuming after startup) and counts in
  `check_idle` – so nothing slips into the short gaps between downloading,
  categories and indexing. The thread `klang-warteschlange` (runs only
  while something is waiting) checks every 250 ms; if things are idle twice in
  a row, it starts the next pack (`start_queued`: first checks again whether it
  is now already contained in the target library – if so, it is skipped with a
  message). `library_dequeue(id?, library?)` removes one or all;
  `LibraryInfo` reports `queue` and `currentPack`. The queue lives only
  in memory.
* **On-disk index** (`klang_music::diskindex`, format `KWIX04`, also reads `KWIX03`):
  `IndexWriter` writes voice records and feature sequences immediately to
  temporary files and collects postings in blocks (8 million entries), which
  go to disk sorted as runs; `finish` merges the runs
  (k-way), drops n-grams with more than 20,000 postings (the search
  skips them anyway) and writes lists delta/varint-encoded.
  `DiskIndex` keeps only offsets, a sparse table of contents (every 64th
  key) and the features in memory and reads lists and
  feature sequences on demand (`seek_read`/`read_exact_at`). The same
  search function (`search_in`) works on both kinds of index; a test
  compares postings and hits with the in-memory index. `AnyIndex`
  also opens older files (format 1/2, in memory).
  Measured with 30,000 scores: build 12–31 s at ≈ 0.2 GB of memory,
  index file 157 MB (previously 241 MB in the in-memory format, ≈ 0.6 GB RAM).
  `DiskIndex` reads through `klang_music::source::ReadAt` – a file, bytes in
  memory, or a file on a web server read by range (`source::remote`: a read
  that isn't there yet fails with `WouldBlock` and is noted; the browser
  fetches the noted ranges and runs the command again). `IndexWriter::set_provenance`
  writes a JSON block between header and voice entries (sources, versions,
  checksums); all readers skip it, since every section is found by its offset.
  The browser version reads a prebuilt package like this (index, scores ZIP,
  text index, facet table, chord statistics – `klang_music::webpack`,
  `scorezip`; built by `crates/klang-libbuild`) and layers the own scores over
  it (`klang_app::weblib`) – see [LIBRARY.md](LIBRARY.md).
* **Chord progression statistics** (`klang_music::chordstats`, part of `KWIX04`):
  during indexing, `score_progression` detects the chord progression of each
  score (all voices except drums, grid of half a bar, or a whole bar in
  odd meters) and stores it relative to the piece's key
  (`Rel`: distance from the tonic × chord quality × inversion). `ChordStats`
  counts transitions separately for major and minor and keeps up to five
  example passages per transition from different pieces (voice, bar, range).
  The selection is pseudo-random but reproducible, and prefers pieces with a
  title and composer. Query `follow(prev, next)`: share among all
  continuations of `prev`; with fewer than 40 transitions of the exact form,
  the basic chords (without seventh/inversion) are counted. The section is
  stored in binary after the table of contents; the last header value points
  to it. Modulations count relative to the main key. 30,000 scores: build
  51–66 s (release build), ≈ 24,000 major and 5,800 minor pieces with a chord
  progression. The statistics come in three groups (`GROUPS`: all, Baroque,
  Bach), assigned by composer (`composer_groups`: word list of Baroque
  composers, "Bach" as a separate word, so not Offenbach). Section
  `KWH2` = several `KWH1` blocks; `KWH1` on its own is still read.

## Harmony (circle of fifths)

* **Harmony in the timeline** (`crates/klang-app/src/harmony.rs::line`,
  `ui/src/harmonyline.ts`): chord progression of the whole piece (`chords_in`
  over all instrument tracks), for each chord the mood of the transition
  (`transition_mood`) and, where applicable, a break
  (`klang_music::harmony::harmonic_break`: not explicable as diatonic, as a
  secondary dominant with a reachable target, as borrowing from the parallel key
  or as a Neapolitan – or a tritone leap without a dominant). The UI loads it,
  throttled, after every change; the timeline draws it at the bottom of the
  ruler, and the Harmony panel picks up the chords at the playback position
  from it.
* **Chords as units** (`Note::chord`): notes of a clip with the same number form one chord.
  `write_mode` gives every written chord the next free number of its clip (`Written.chord_ids`)
  and appends to a clip of the target track that ends right at the position (the clip grows) instead
  of starting a new one. `chord_groups` names every unit (`identify` over its pitch classes, bass =
  lowest note) – it travels with the harmony line (`HarmonyLine.groups`), so the timeline draws a frame
  with the chord's name around each unit and the Harmony window reads them without a call of its own.
  `replace_chord` sets a unit anew in four parts at the same place, length and number (`harmony_replace_chord`,
  agent tool `replace_chord`); `harmony_place` is `harmony_write` that also says where the chords went.
  * **Timeline:** a click on a note of a unit selects the whole unit, a second click on the fully
    selected unit just that note; dragging moves what is selected, the right edge of a selected unit
    changes every length by the same amount. Notes moved in time away from the rest of their unit
    leave it (`leaveChords`); moving the whole unit or a voice up and down keeps it. The menu of
    selected notes: "Group as chord" / "Ungroup chord".
  * **Harmony window, live:** with a clip of units selected (`boundClip`) the progression is that clip's
    units in time order. A click on a chip picks the current chord (selects it in the timeline, moves the
    cursor there), suggestions continue from it, "+" / double-click place the next chord after it
    (`place` → `harmony_place`; Insert makes room, Overwrite replaces what follows), "↻ instead of …"
    swaps it (`replaceCurrent`), "Remove chord" deletes it – each one undo step. Without a bound clip the
    first chord added (with the starting tonic) starts a clip in the target track and selects it. The
    progression updates optimistically and waits (`pendingChord`, `awaiting`) until the harmony line has
    the new units, so quick clicks don't act on an old state. "Group chords" turns the simultaneous notes
    of a selected clip without units into units.
* **Inserting** (`harmony::write_mode` with `insert`): a batch of
  "make room" (all clips from that point onward move, note clips spanning the
  point get longer, notes after it move along, notes spanning the point end
  there) and the chords in the gap – one undo step.
* **Accompaniment for a melody** (`klang_music::accompany`, `crates/klang-app/src/harmony.rs`
  `melody_view` / `accompany` / `melody_fit`, commands `melody_view`, `melody_accompany`,
  `melody_fit`, agent tools `analyze_melody`, `harmonize_melody`):
  * **Key of a line** (`melody_keys`): a pitch-class histogram where long notes, notes on strong
    beats and notes before rests weigh more and the last note pulls hard, correlated with the
    Krumhansl profiles of all 24 keys (+ last note on the tonic, first on tonic or dominant): the
    three best with their fit, the notes outside the best key, pentatonic (at most five pitch
    classes carry it), and four-bar windows – another key there only when it explains the window
    clearly better (0.15) than the line's own; a rest under two bars joins the window before.
  * **Chords** (`harmonize`): one per slot (a bar, half a bar …) from the bar of the first note to
    the end of the last. Every chord of the style's stock (`Style`: Einfach I IV V vi, Pop, Choral
    with V⁷ and secondary dominants, Jazz with seventh chords and ii–V) gets a fit per slot (`fit`:
    melody notes as chord tones, weighted by length and metre; short notes on weak beats may pass,
    held-over notes count like weak ones); between slots the step score comes from
    `harmony::suggest`. A Viterbi search finds the best progression; it opens on the tonic, closes on
    it (more so when the melody does), wants the dominant before the end and no unresolved
    secondary dominant last. Per slot the three next best chords come along (`alternatives`).
  * **App:** the melody is a pitched track (or one clip) that isn't the chord track; `accompany` only
    proposes, the UI and the agent write it with `write_mode` (overwrite, never onto the melody's own
    track) as chord units – the Harmony window then binds the progression to them. For the picked
    chord `melody_fit` lists the style's chords by fit there ("Fits the melody here", click =
    candidate, double-click = swap). The window's section shows the melody's key chips (click = work
    in that key), out-of-key notes, pentatonic and modulations, refreshed with the notes.

* **`klang_music::harmony`** – theory in the core, shared by UI and
  agent:
  * `Chord` (root, quality, bass).
  * German spelling relative to the key (natural-note degree + alteration, so
    As (A♭) instead of Gis (G♯) in C major, B = English B♭).
  * `describe` returns the degree with figured-bass figures (V⁶₅, I⁶₄, N⁶, V⁷/vi),
    the Riemannian function (T, Sp, D⁷, DD, (D⁷) Tp, s⁶₅, sN, Đ) and the role in
    words.
  * `parse_chord` accepts symbols (`G7`, `fis°`, `C/E`, `Es`) and degrees (`ii6`,
    `V7/V`, `♭VI`, `N6`).
  * `suggest` follows rule tables per degree (major/minor, with category and
    reason); for chords outside the key it follows root movements (falling
    fifth first) and common tones.
  * `transition_mood` assigns a mood to every transition (`Mood`: resolving,
    tense, surprising, bright, dark). The order of the checks:
    cadential six-four → deceptive cadence (dominant one step up) →
    chromatic mediant relationship → resolution (falling fifth from the dominant,
    leading tone, plagal) → to the dominant → sound of the target. Suggestions
    and cadence templates carry it too.
  * `cadence_paths` searches for multi-step paths to the cadences (`goal_of`:
    authentic, plagal, half, deceptive, Phrygian half cadence). The search:
    - Depth-first search over the best 8 rule continuations (no tonicizations,
      no repetition, no return to the starting chord along the way, ending on
      the tonic).
    - A cache keyed by (last, second-to-last) chord, ≈ 1–2 ms for 4
      steps.
    - Scoring: geometric mean of the step weights × 0.93 per additional
      chord. The weight comes from outside (`weight`), so that the app can
      factor in the library.
    - Per cadence: the best path and the best longer one (`longer`), if it
      reaches at least 75% of the score.
  * `cadences` holds the templates; `detect_chords` detects chords in notes
    (weight per pitch class, the seventh counts half, the bass note favors the
    root).
  * `voice_chord`/`voice_progression` voice in four parts via a search over all
    positions: costs for voice movement, parallel fifths/octaves, doublings,
    leading tones and sevenths.
* **`crates/klang-app/src/harmony.rs`** – key of the project (histogram of the
  instrument tracks), chords of a track, preview (sound of the target track,
  otherwise the plucker), writing as `AddTrack`/`AddClip`/`SetClipNotes` in one
  `Command::Batch`, suggestions with frequencies from the loaded index
  (`suggest_with_library`, plus frequent continuations without a rule) and
  playing example passages. `library_open` takes a range (`range`)
  that the score view highlights.
  * Paths to the cadence (`paths_for`): weight per step =
    ½ · rule value + ½ · min(1, 2 · share in the library), share via
    `ChordStats::share` (like `follow`, without examples). Every path carries the
    shares of its steps (`shares`).
* **`ui/src/components/harmony.ts`** – circle as SVG:
  * three rings, rank badges, arrows colored by mood;
  * a separate arrowhead marker per mood, because markers do not reliably
    inherit the stroke color;
  * overlay for a path or a cadence: arcs with a dark halo,
    numbered steps; the same chord twice yields a loop and
    numbers side by side.

  The overlay has two states: hovering (`hover`) takes precedence over the
  pinned one (`st.pinned`). While it is visible, suggestion arrows and badges
  are dimmed.

  Also in the panel: legend (hovering over it uses `data-mood` to fade out the
  other moods), "Paths to the cadence" below the circle, history, grouped
  suggestions with a mood dot, share bars and examples, cadence cards.

  New panels find their place via `PanelDef.place` even in an already
  saved layout (here: above the agent chat).

## Counterpoint and fugue

* **`klang_music::counterpoint`** – works on `VNote` (pitch, onset,
  duration in beats).
  * `check(voices, names, key, bpb)` goes through all onset times:
    * Parallels: two voices move in the same direction from fifth to fifth
      or from octave/unison to octave.
    * Hidden parallels: outer voices only, leap in the upper voice.
    * Voice crossing.
    * Dissonance on a strong beat: only allowed as a suspension, i.e. held
      over or re-struck and resolved stepwise downward.
    * Dissonance on a weak beat: approached or left stepwise.
    * Range per voice name, leaps (beyond an octave, tritone, augmented second
      in minor), spacing.

    The order of the voices comes from the names, otherwise from the register.
  * `generate_line` generates a voice against existing ones via dynamic
    programming over pitch pairs (previous, current). The costs
    follow the rules of voice leading: consonance on strong beats, passing tones,
    suspensions, contrary motion, a step in the opposite direction after a leap,
    no parallels, ceiling and floor set by the neighboring voices. `invertible`
    avoids fifths (double counterpoint at the octave). `complementary_rhythm`
    moves where the reference voice holds.
* **`klang_music::fugue`**:
  * `answer`: real or tonal (the fifth in the head becomes the tonic).
  * `transform`: diatonic inversion, retrograde, augmentation, etc.; in minor,
    the minor seventh before the tonic becomes the leading tone.
  * `strettos`: all distances × intervals, filtered with `check`. Free
    dissonances are counted too.
  * `countersubjects`: variants above/below the subject, also checked with the
    voices exchanged at the octave.
  * `plan_fugue`: the framework. Exposition (entry order alto–soprano–tenor–bass),
    episodes (sequence of the subject head over falling fifths to the target key),
    middle entries (relative key transposed diatonically, subdominant),
    stretto, pedal point, cadence via `voice_progression`. Free voices
    are generated by `generate_line` against everything already in the section.
    Measured: 0 voice-leading errors in the test plans.
* **`crates/klang-app/src/fugue.rs`** – subject from a clip (key estimated from
  the subject), creating the voices as tracks (organ in the bass with a pedal stop),
  multi-voice preview and `check_tracks` over all instrument tracks. Plus
  five MCP tools: `fugue_subject`, `transform_melody`, `countersubject`,
  `write_fugue`, `check_counterpoint`.
* **`ui/src/components/fugue.ts`** – cards for subject/answer, transformations,
  strettos, countersubject, plan (section strip), checker. The findings go
  to the timeline via the signal `counterpointMarks`: tinting of the tracks
  and a strip in the ruler.

### d) Sound workshop
* Eight instruments (`InstrumentKind`), each with self-explanatory parameters,
  described by `crates/klang-app/src/sound.rs::spec(kind)` – groups, limits,
  words at the ends of the controls, fields, preview patterns. The UI
  (Sound tab, `ui/src/components/sound.ts`) and the agent
  (`list_instruments`) are built from the same description; parameters
  are validated in the core (`validate_params`).
* **Fields** (`sound::fields`): Character, Timbre, Space – two axes each
  and named starting points. Timbre and Space are the controls themselves
  (`farbe`/`rauheit`, `breite`/`raum`); Character is a fixed
  mapping per instrument (`charakter_params(kind, x, y)`), the position
  is stored in `charakter.x/y`. The controls of the fields are disjoint (test), so
  `apply_field` never changes another field. The default values of the
  Character controls are the mapping at the home position. Dragging goes through
  `sound_field` (one request after another, the newest wins) and is
  merged into one undo step (a batch of one command
  merges like that command).
* **Sound library** (`crates/klang-app/src/sound_library.rs`, "My sounds"): a
  file `klaenge.json` in `Musik/Klangwelt/Klänge` (with
  `KLANGWELT_BIBLIOTHEK` set, in that folder – tests never touch the real
  sounds). The complete instrument is saved (`normalize`: missing
  controls get their default value, unknown ones are removed, curves are
  checked), so that new default values do not change a saved sound. Names are
  unique per instrument; saving under an existing name replaces the sound
  (the name stays). Writing is atomic (`.neu` + rename); an unreadable
  file is never overwritten. Loading = one `SetTrack` (one
  undo step). Every change reports `sounds-changed`, so that the
  UI also shows changes made by the agent; the UI itself determines which
  sound is "on" by comparison (all controls, plus the curves for the synth).
* **Sound shaping after generation** (`sound::shaping_of`, `klang_dsp::live::FxChain`; offline `klang_dsp::fx`):
  distortion → warmth → beating → roughness → color → distance → width. Width is a
  side signal (delayed copy without lows); `PlacedClip` carries mid and
  optionally side (left = M + S, right = M − S); in mono the side is dropped.
  * **Distortion** (`klang_dsp::distortion`, params `verzerrer.art|drive|ton|mix|form`,
    `Shaping::verzerrer`): tube, fuzz, wavefolder, bitcrusher, filter sweep, octave
    shimmer. The nonlinear part runs 4× oversampled (two polyphase IIR half-band
    stages up and down; the dry signal takes the same down path, so dry and wet stay
    aligned). Level: a static makeup measured on a test chord per setting, then a
    100 ms follower that holds the wet signal at the dry one's level (±12 dB), so
    drive changes the sound, not the loudness. Switching fades over 10 ms, controls
    glide over 20 ms; off or mix 0 passes the signal through bit for bit. The sweep's
    LFO phase follows absolute time (live and export agree); the shimmer (grains at
    double speed with feedback) rings up to 2.5 s, which the bus tail waits for.
    Presets: `sound::DISTORTION_PRESETS` (`apply_distortion`), the UI's
    `components/distortion.ts` (`distortionBox`, reusable), agent tool
    `set_distortion`; three of `harmony::HARMONY_SOUNDS` bring one along.
  * **Plucker** (`synth::pluck`, extended Karplus-Strong): `helligkeit`,
    `abklingen`, `koerper`, `anschlag`.
  * **Drums** (`klang_dsp::drums`): kick drum (sine sweep down to the
    fundamental, click, warmth), snare (tuned shell + filtered noise),
    clap, hi-hats (the open one is choked by the next hi-hat), toms – each
    with a tunable fundamental. Tests measure the fundamental via `hit_pitches`.
    Plus rim (two short tuned tones, follows the snare shell), cowbell
    (two square tones at 540/800 Hz with band-pass), ride and crash (six
    inharmonic partials plus noise) and shaker (noise swish) – without
    their own controls, derived from the snare and hi-hat controls.
    Every note sounds: `drums::voice_for` gives keys without a drum (and
    every key once the control `tasten` = 1, "Keys: pitch") a tuned drum
    that settles on the note's pitch – kick drum below C3, tom up to B4,
    snare from C5 – by retuning the kit's fundamental for that one note.
    Drum keys of the drum kit keep the kit untouched (bit for bit, tested);
    live voices and the offline render share `voice_for`.
    A hit's `tune` (and, in the drum kit, the track's pitch – `sound::kit_tune`) tunes it
    like a sampler: the hit is generated at `drums::tuned_rate` (sr · 2^(−tune/12)) and
    played at the output rate, so every part of the drum – fundamental, noise, filters,
    decay – moves together; the key stays the drum. In the UI ↑ / ↓ and the menu's
    "Tune" change `tune` on drum-kit tracks (`tuneSelectedHits`) instead of moving hits
    to other drums; the track header (`.keys-mode`), the hits' menu and the Sound window
    carry the keys switch (drum kit ↔ pitch), and the expression lane offers "Tuning".
  * **Bass** (`klang_dsp::bass`): PolyBLEP saw/square, TPT low-pass with
    envelope, sub-octave, saturation, monophonic glide on tied notes.
  * **Organ** (`klang_dsp::keys::organ_note`): additive. The partials of the
    drawn stops are stored in a wavetable per note. It is two
    fundamental periods long so that 16′ (half frequency) fits into it; partials
    above 0.45·sr are dropped. Pipe speech 15–90 ms depending on register, wind
    noise as filtered noise, tremulant.
  * **Harpsichord** (`keys::harpsichord_note`): two Karplus-Strong choirs (8′ and
    4′, slightly detuned), bright quill pluck, lute stop damps,
    damper noise on release.
  * **Synth** (`klang_dsp::pad`): 1–7 voices per note (PolyBLEP, sine ↔
    saw ↔ square) with up to 30 cents of detune, sub, shimmer, 24 dB
    low-pass (2 × SVF) with LFO. The envelope is drawn
    (`Instrument::curves`: "laut" (loudness), "hell" (brightness) as [second, value]);
    after the last point the value holds, after release it fades out over
    `ausklang` seconds. The pulse follows the project tempo (`spb`). Presets in
    `VERLAUF_PRESETS`.
  * **Brass and woodwinds** (`klang_dsp::wind`, `Patch::Wind`; kinds `brass`, `woodwind`):
    one voice for all of them (`klang_dsp::blown`, `BlownVoice`), played from what was
    **measured on recordings** (`klang_dsp::voicing`, a `Voicing` per instrument).
    - **The tone** is a sum of up to 64 partials from one phase. Only the first two are in
      step: with all of them in step it is one pulse per period, as close to a real bell –
      and heard as a buzz; the others have fixed phases of their own, as a room mixes them.
      Their levels: the instrument's **envelope** over the frequency
      (26 third-octave bands from 50 Hz – a trumpet's peak near 1.3 kHz, an oboe's and a
      bassoon's formants), and above its **knee** a fall in a straight line of dB per kHz
      that depends on velocity and pitch (trumpet: 16.5 … 4 dB/kHz, ×0.84 per octave up).
      The fall follows the loudness of the moment (a little later than the loudness itself,
      so the lows speak first), every 16 samples; then all partials together are set to the
      wanted RMS – loudness and brightness are separate curves (after Horner & Beauchamp,
      Dannenberg). Per note the partials are a few dB uneven (a hash of pitch and partial),
      and while a note is held every partial wanders by about a decibel on its own (`sway`).
      A clarinet's even partials are missing below 900 Hz in its low register; a flute's and
      a clarinet's fundamental stands out when played softly; high woodwind notes carry
      their partials further against the fundamental (`lift`).
      A **saxophone** does not get brighter along a slope: below about 600 Hz it has its
      body (the first partial, on low notes the first three), and everything above comes
      and goes as one – 15 dB down when blown hard, 30 when played softly, on all notes
      alike. Its fall is therefore a **shelf** (`Voicing::shelf`, `reach`,
      `voicing::above`): reached within 0.3 kHz above the knee (or above the fundamental
      where that lies higher), beyond which all partials stand back by the same amount;
      what is left of the slope lies in its envelope. And its buzz is there almost at
      once (`Voicing::lag`: the brightness follows the loudness five times as fast as a
      trumpet's – measured: the upper partials are 10 ms behind the first, not 50).
      With a straight fall fitted to the same notes the saxophone was half as bright as
      the recordings and was heard as beside the mark.
      Matching the averaged spectrum was not enough – it was still heard as artificial.
      What the recordings show beyond it (`blown_texture`), and the model now has:
      the partials above the body make **one pulse per period** (`Voicing::scatter`
      0.25: nearly all at one place; scattered, as the other winds have them, the buzz
      is gone); **no pulse falls quite where the last one did** (`Voicing::rasp`, `RASP`:
      the partials above the knee are early or late together by a quarter of a percent
      of the period, the body stands still – so what does not repeat sits on the pulse
      and grows with the frequency, 20 dB under the partials at 3 kHz, instead of lying
      beside the tone as hiss); a held note **stands still from moment to moment**
      (the fundamental moves by 0.1 dB, not 0.5) while its partials drift apart slowly
      (`shimmer` 0.35, `sway` over 0.3 s); it is **at its loudness with the attack**
      (`bloom` 0: no swell after the rise) and **scoops** into loud and low notes
      (`settle_loud`, `settle_low`: 5 cents at mf, 12 at ff, 25 on its lowest notes,
      gone after a sixth of a second).
    - **The room** (`room_db`, `Voicing::warm`): the recordings were made close and on the
      instrument's axis – thin lows, bright highs. As a room gives an instrument back, the
      lows are fuller and the highs milder (about 2 dB per octave around 1 kHz, by the
      instrument's `warm`); without it the winds were heard as artificial, not warm, without
      body. The track's defaults go with it: no chorus, a little more warmth and room.
    - **Noise:** a grain on the tone itself (low-passed noise modulates it by about half a
      percent: it follows the tone's own spectrum and is gone when the tone is) and a
      little breath beside it (a flute's is audible). Recordings show about twice as much
      between the partials, but that was heard as noise. No tongue burst, no gated noise:
      both were heard as crackle.
    - **The player:** a fast rise (an accent overshoots), long notes bloom, tongued ones
      taper, the last note of a phrase fades; the pitch starts flat and settles (low brass
      notes more); pitch, loudness and brightness wander by what was measured per instrument;
      on a held note vibrato comes in after a quarter of a second (by the instrument:
      trumpet and saxophone more, horn and clarinet hardly), moving loudness and brightness too.
      `blown::phrases` finds every note's neighbours (chords lead voice by voice):
      more than 45 ms after the note before = tongued out of silence; right after it = tongued
      softly (the note before is stopped 20 ms early, it never gets silent); overlapping by
      more than 12 ms = slurred (the pitch glides, a dip). In the live mixer the neighbours
      travel in the note's `Plan` (`gap`, `cut`, `glide_from`, `glide_to` – also over the wire
      to the AudioWorklet, `NOTE_FIELDS` 14).
    - **The tube** (brass): the partials pass a delay line as long as the instrument is for
      the note (its pedal, the mode the lips pick), with the bell at its end as a low-pass
      that throws the lows back. For a held note it is taken out of the partials' levels
      again (`undo`), so it shapes only what moves: the attack builds up round trip by
      round trip, slurs flip between resonances, a note rings out. It is driven, not
      self-oscillating: it cannot go wild and the pitch is exact. The ring in the arena slot
      is as long as the round trip and cleared at the start (reading a longer one picked up
      the note before: a click).
    - **The controls** (`wind::voiced`): `koerper` blends the brass along trumpet (0.12),
      flugelhorn (0.28), trombone (0.55), horn (0.70), tuba (0.95); woodwinds blend flute,
      oboe, saxophone and bassoon by `koerper` and `luft`, and toward the clarinet with
      `hohl`. `helligkeit`, `schmettern`, `ansatz` and `luft` count from where the
      instrument's starting point has them (`Voicing::at`) – there it is as measured.
      `daempfer` is a straight mute on the envelope, `hohl` takes brass's even partials.
    - **Measuring** (`klang_dsp::blown_lab`, tests only, `KLANG_REF_DIR=<folder>`): reads
      recorded chromatic scales (the University of Iowa Musical Instrument Samples: trumpet,
      trombone, horn, tuba, flute, clarinet, oboe, alto saxophone, bassoon at pp/mf/ff – free
      to use, never in the repository) and analyses recordings and model alike:
      `blown_survey` prints what a voicing is made of (knee, fall per dynamic and octave,
      the envelope as a table, the attack, the pitch as it settles, wander, noise, even
      against odd), `blown_fit` finds the spectrum numbers of a voicing from all notes at
      once (least squares over the partials that stand clear of the noise: the envelope,
      the fall for pp, mf and ff, `lift`, `first_soft` – tried with several knees, falls
      per octave and shelves; this is where the saxophone's shelf showed),
      `blown_texture` compares what a held note is like beyond its spectrum (how much of
      a pulse per period the upper partials make, how the partials move and whether
      together, what does not repeat from period to period and where in the period it
      sits, the noise against the partials beside it),
      `blown_reference` compares note by note, `blown_side_by_side` writes
      real and model one after the other for the ear. The flugelhorn is derived from the
      trumpet (no recording). `wind_compare` (klang-app) renders every starting point as it
      sounds in the app and checks each phrase for clicks (jumps in the highs, kinks,
      glitches between periods) and where the mix reaches the limiter.
    The waveguide voices that were there before (`BoreVoice`: lips, reeds, air jet) are kept
    only to compare with (`wind::render_bore`). One `WindVoice` serves the live mixer and
    `render_wind` alike (tested equal). The instruments are the Character field's starting
    points and pick the General MIDI program in the MIDI export.
* The sound report (`sound::report`) measures the rendered sound
  (fundamental of the kick drum, snare shell, hi-hat brightness, bass pitch
  without sub) and returns a display + words for UI and agent.
* **Song structure** (`crates/klang-app/src/song.rs`, `ui/src/components/song.ts`): a
  `SongPlan` consists of roles (`Layer`: role, instrument, sound starting points,
  gain) and sections (`Section`: bars, kind, intensity 0–2 per role) plus
  tempo, key and chords (`kh::parse_chord`). `generate` deterministically
  creates one track per melodic role and one drum track from
  all drum roles (via the grid from `rhythm`), one clip per section.
  The kind shapes volume and note brightness (`shape`); a build-up with
  transitions ends in a snare roll. `AppState::song_write` writes everything in
  one batch and remembers the generated tracks (`song_tracks`, cleared on
  open/new), so that regenerating replaces them.
* **No rendering:** `build_arrangement` only prepares the note clips for the
  live mixer (cached per clip) – a generated song is there in a few milliseconds.
* **Rhythm** (`crates/klang-app/src/rhythm.rs`, `ui/src/components/rhythm.ts`): 33
  genre patterns (steps 1–16 per drum, after "Pocket Operations") and the
  step grid as a view onto a drum clip. `grid_notes` turns
  the grid into notes with accents (backbeat loud; in-between snares quiet,
  unless the bar has no snare on a quarter note – then the pattern itself is
  syncopated, like the dembow) and swing (odd sixteenths up to 2/3 of a
  step later). `grid_from_notes` reads back; because swing only pushes notes
  later, a note up to 0.67 steps after an odd sixteenth belongs to that
  sixteenth. `toggle` only changes notes of the drum on that one
  step (expression and other keys stay), `apply_swing` moves drum
  notes to step + swing. A cymbal on at most two steps is a
  crash, otherwise a ride. New tracks get the genre's Character starting
  point.
* Planned: modal synthesis (bells, wood, metal), effects.

## Room (`klang_core::stage`, `ui/src/components/room.ts`)

The tracks as an orchestra in a hall: every track can have a **place**
(`Track.place`, metres: x right, y up, z forward from the conductor's podium) and
the project a **stage** (`Project.stage`: the listener's ears, its yaw, on/off).
Both are plain patch fields (`SetTrack { place }`, `SetProject { stage }`, `null`
clears them), so moves are undoable, merge per drag (merge key) and land in
saves, diffs, merges and the agent's schema without anything of their own.

* **Mix law** (`stage::mix`, one function used by arrange and the snapshot's
  `stageMix`): from the distance r to the ears and the angle θ to the side of
  the head (sin θ = right / r, front and back alike) – pan `0.8·sin θ` (replaces the track's pan), level `−20·0.7·log10(r/5)` dB (at most
  +6 dB, from 0.5 m on), `far = 1 − e^(−(r−2)/18)` (plus 20 % of "behind"), and
  the interaural delay `0.0875/343·(θ + sin θ)` (Woodworth). Not a full HRTF on
  purpose: level, delay and the room's reverb carry the direction, and every
  sound stays mono-compatible.
* **Built on what's there:** `far` goes the way the instrument's own "Room"
  control goes – the reverb send and the distance dulling of its effect chain
  (combined as `1 − (1−a)(1−b)`), so a far player is darker and wetter like a
  near one with much room. Audio clips get the send from `far` alone. Without a
  stage (or with it off, or for a track without a place) everything is
  bit-identical to before; `far` is quantized to 1/64 and part of the
  pre-render key, so a note track is rendered anew only when its distance
  changes by a step, not on every pixel of a drag.
* **Delay between the ears** (`klang-engine`): `PlacedClip.itd` / `NoteClip.itd`
  in frames (> 0: the left ear later), at most 1 ms. Clips read the later ear at
  a whole-frame offset; live buses run each ear through a 256-frame ring with
  fractional delay and a 30 ms glide, so dragging never clicks. Wire format:
  7 fields per clip.
* **UI** (`components/room.ts`, geometry in `roomgeo.ts`): Canvas 2D with its
  own orbit camera and projection – spheres, one box, a textured face and lines
  need no 3D library (nothing extra in either build). Painter's
  order by depth; the score on the desk is an offscreen canvas mapped onto the
  tilted face in small affine triangles. Drags send at most one command at a time
  (the newest waits), the first makes the undo step, the rest merge.
  `roomTarget(key)` tells tests where an object was drawn.
* Tests: `stage.rs` (mix law), `klang-app` `room_tests` (rendered sound: right
  louder, left later), `klang-engine` (clip and live ITD), `tests/unit/roomgeo.test.mjs`,
  `tests/web/room.test.mjs`.

## Agent via MCP

```
Claude Code ──HTTP──┐                       ┌─ project-changed ─▶ UI (live)
                    ▼                       │
Claude Desktop ─stdio─▶ klangwelt --mcp ─HTTP─▶ klang-mcp (127.0.0.1:7419) ─▶ app/src/mcp.rs ─▶ klang_app::agent ─▶ AppState
                       (bridge)                  JSON-RPC, written in-house        tools           Session/Engine
```

* **`crates/klang-mcp`** – an in-house, lean MCP: JSON-RPC 2.0 (`initialize`,
  `ping`, `tools/list`, `tools/call`), transport "Streamable HTTP": responses to
  `POST` as JSON, plus the event stream `GET /mcp` (`text/event-stream`,
  chunked). It stays open until the client closes it, and carries only
  keep-alives (an SSE comment every 20 s; otherwise e.g. Node/undici aborts after
  300 s of silence). Blocking, with threads instead of an async runtime.
  Security: loopback only, Origin check against DNS rebinding, optional token.
  Protocol versions 2024-11-05 to 2025-11-25.
* **Who is connected?** (`klang_mcp::Presence`) Open connections count:
  * Event streams: an MCP client such as Claude Code with a configured server
    (MCP SDK) opens its stream right after `notifications/initialized` and keeps
    it until it exits.
  * Requests that are still running – such as a waiting `chat_poll` (long poll).
  * The server notices a close immediately: the stream thread checks every 250 ms
    via `peek`; running requests end with their response. After the
    last stream has closed, the client still counts as connected for `STREAM_GRACE` (3 s),
    so that a brief reconnect does not flicker.
  * Clients that never open a stream (scripts that call tools directly)
    count for `AGENT_GRACE` (2 min) after their last request. `DELETE` ends
    a session immediately. Requests without a session together count as one client.
  * `AppState::agent_connected`: an agent is listening, working or connected in this way.
    `AppState::tick` (both shells call it periodically) checks the agent state twice per
    second (`watch_agent`: listening, working, tasks in progress, connected) and sends
    `chat-changed` when it changes – also for changes without an event of their own (a
    lease or the minute after the last tool call running out, a client going away).
    The bar shows "Agent listening", "Agent working on #n" (or both), "Agent ready",
    "No agent connected" (only after more than a minute without a sign) or "Agent off"
    without a server.
  * The stdio bridge keeps a stream open for its client (in its own thread,
    reopening it after an abort) and ends the session when the
    client stops.
* **Connecting via prompt** (`agentPrompt(url)` in `ui/src/components/chat.ts`):
  the agent chat offers exactly one text to copy. In it, a Claude Code session
  reads how to operate the endpoint via HTTP without any MCP setup (curl:
  `initialize` → `result.instructions`, `tools/list`, `tools/call`) and how to
  start a listening subagent. The server needs nothing special for this:
  requests without `Mcp-Session-Id` and without an `Accept` header are answered
  and count as an anonymous client. The e2e test runs the curl lines from the prompt
  (`initialize`, `chat_poll`) verbatim.
* **`klangwelt --mcp`** (`klang_mcp::bridge`) – stdio bridge for clients that
  start servers as a process.
  * If the app is not reachable, `app/src/cli.rs` starts it once itself:
    the same program without arguments, without inherited pipes, detached from the
    client's job object, so that the window survives the end of the bridge.
  * After that, the bridge waits until the port responds.

## One program (`app/src/main.rs`, `app/src/cli.rs`)

At startup, `klangwelt.exe` decides from its arguments what to do:
* **Window:** without arguments or with a `.klangwelt` file.
* **`--mcp`:** the bridge.
* **`index …`:** the library; this used to be the separate program `klang-index`.
* **`--help`, `--version`.**

Details:
* **No console window:** the release version is a GUI program
  (`windows_subsystem`). For output it attaches to the calling console via
  `AttachConsole` – only if the output is not redirected anyway.
* **Project file while the app is running:** with a project file, the program
  first asks a running instance via the MCP tool `open_project`. That
  instance reports `open-file` to the window, which opens it the normal way (asking
  first if there are unsaved changes). Only if no instance responds does
  a new window open.
* **No library next to the program:** `crate-type = ["rlib"]` – the code
  lives in the exe, no `klangwelt_lib.dll`. For Android/iOS, Tauri would need
  `cdylib`/`staticlib` again.

**Release without an installer:** `npm run release` in `ui/` builds the UI and
then runs `cargo build --release -p klangwelt --features tauri/custom-protocol`.
* The feature switches Tauri into production mode; the UI is
  embedded.
* The result is a single file, `target/release/klangwelt.exe`.
* Publisher, copyright and description from `bundle` in
  `app/tauri.conf.json` end up in the exe's file properties.
* **`crates/klang-app/src/agent.rs`** (shared by desktop and browser; the HTTP server lives in `app/src/mcp.rs`) – over 30 tools. Changes run as a `Command::Batch`
  labeled "Agent · …" through the same session as the UI; afterwards
  the app sends `project-changed` (new snapshot) and `agent-activity`
  (message in the UI). Pure view changes (note view,
  track heights) create no undo step.
  * `Agent::call` wraps every tool: it marks the agent as working (`Chat::touch`, except a
    waiting `chat_poll`), compares track/clip IDs and the revision before and after and adds
    `revision`, `change` (the summaries passed to `changed`, collected per thread) and
    `created` / `removed` to the response, and adds `cancelRequested` (also to error texts).
  * **Revision** (`Session::revision`, klang-core): a process-wide counter that moves with
    every content change, undo and redo (not with view changes; a newly opened project never
    repeats one). `get_project` returns it, `execute {ifRevision}` checks it under the same
    lock as the change (`AppState::execute_if`). `get_project {trackIds, fields}` filters
    (`"tracks.name"` = field of every track).
  * **Placeholders** in `execute`: an object with `"ref": "$bass"` gets a real ID from
    `Project::alloc_id` before the commands are parsed; `"$bass"` in `id`/`trackId`/`clipId`
    is replaced by it. New tracks/clips may omit `id` (= 0, new).
  * **Compact notes** (`crates/klang-app/src/notation.rs`): wherever a command has
    `"notes": "<text>"`, the text (`C4 1 · E4 .5 v100`, chords with `+`, rests `r`, `@start`,
    German note names) becomes the JSON note list.
  * **`batch`**: runs tool calls in a row; `Session::mark` marks the start (with what can be redone),
    `Session::squash` merges all undo steps since then into one, `Session::rollback` reverts
    them at the first error, redo included. `"$0.trackId"` takes a field of an earlier result; placeholders
    of an `execute` stay valid for the following calls.
  * **Change history**: `history` (the table of `history::view`, compact: tempo, meter and key
    only where they change, flags only when set, at most `limit` rows around the current step),
    `checkpoint`, `goto {step | checkpoint}`, `variant_new {name, step | checkpoint}`,
    `variant_switch`, `variant_list`. Variants and checkpoints are found by ID or name (shown or
    stored, any case). `combine {base, others, choices, dryRun}` turns `history_merge_plan` into
    decisions with IDs ("tempo", "track 12", "track 12 bars 5-6"); conflict options carry the
    notes of each version in those bars. Without a choice for every conflict nothing changes and
    the response lists `open`; otherwise `history_merge_apply`. `"*": variant` decides every
    conflict that variant is part of. The tools that move or mark the history are refused
    inside `batch` (its squash/rollback only knows its own steps).
* **Chat** (`crates/klang-app/src/chat.rs`): the UI writes tasks
  (`chat_send`), the agent picks them up with `chat_poll` – a long poll over
  `Mutex` + `Condvar` that waits up to `timeoutSeconds` and returns
  immediately as soon as something new arrives. Picking up **reserves** a task for the
  poller's `client` ("claimed by …") for `leaseSeconds` (default 60): without a
  `chat_reply` in that time it is offered again (`redelivered`). The poll checks for leases
  running out in its 1 s slices; in the browser the web worker asks again every 5 s. A
  reply confirms the task (never offered again); with `done` it is finished.
  `chat_peek {sinceId}` reads messages without picking up. A short message of stop words
  ("Stopp", "stop #3", all UI languages) or the stop button (`chat_stop`) stops tasks:
  not picked up yet → cancelled, in progress → `cancel_requested` until the agent finishes it.
  While a poll is waiting (plus a 30 s grace period), the UI shows "Agent listening"; a task
  in progress or a tool call in the last 60 s shows "Agent working on #n".
  **Roles:** a listener subagent (small model) only polls and confirms, the main session
  starts a worker subagent per task and passes follow-ups on (subagents can't start
  subagents in Claude Code, so the listener sends tasks to the main session). The connect
  prompt, the server instructions (`ROLES`) and the MCP prompts `zuhoeren` (`LISTENER_BRIEF`,
  worded identically in `.claude/agents/klangwelt-zuhoerer.md` of the desktop) and `arbeiten`
  (`WORKER_BRIEF`) describe them; in Claude Code `/mcp__klangwelt__zuhoeren`.
  Empty poll responses are deliberately minimal so that the subagent runs for a long time.
  The poll waits in 1 s slices and in between checks via
  `klang_mcp::caller_gone()` (thread-local connection, non-blocking
  `peek`) whether the client has hung up. If so, it picks up nothing, and the next
  poll reports the abort (`abbruch`) with a suitable wait time.
* **Prompts:** besides `tools/*`, `crates/klang-mcp` also answers
  `prompts/list` and `prompts/get`.
  Event: `chat-changed`.
* **The agent's "ears":** `klang_dsp::features` measures the spectral
  centroid, low/high share, attack centroid and decay time (T60).
  `crates/klang-app/src/sound.rs` translates the measurements into words (dark/bright, thin/warm,
  soft/hard, short/long). The thresholds are calibrated and secured by a test
  (`cargo test -p klang-dsp print_calibration_grid -- --ignored --nocapture`).
  This lets the agent implement "warmer and softer" step by step and check the
  result – the Sound tab shows the same measurements.

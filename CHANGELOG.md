# Changelog

All notable changes to Klangwelt. The browser version and the desktop app share
one version number: the date and time of the release, so `2026.11.21+1430` is
21 November 2026, 14:30. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

This file is generated from the JSON files in [changelog/](changelog/README.md),
which also says how to add an entry. The app shows the same entries in its own
language under the gear menu → What's new.

## [2026.12.8+1246] - 2026-12-08 12:46

### Added

- **Copy and paste in the timeline – also several times at once:** Ctrl+C copies the selected notes, a marked time range or a clip – a techno bar, a few chords from the chord track. Ctrl+V puts the copy right after it, and again after that with every further press, so a bar becomes a beat in a few keystrokes; with a spot clicked in a track it lands there. Ctrl+Shift+V asks how many times and puts them one after the other in a single undo step. Drums snap to whole bars, chords keep together as chords. Also in the right-click menu of notes, clips and the ruler.
  - Technical: ui/src/clipboard.ts (keyboard, menus, repeat dialog) over the pure ui/src/pasteplan.ts (copySpan/copyUnit/planPaste: a paste stamps into the clip there or one ending there, else a new clip; chord ids renumbered); tests/unit/pasteplan.test.mjs.
- **Incremental beats: each bar is the one before plus its differences:** with “Incremental” switched on (in the Rhythm window, or in the right-click menu of drum notes), a hit you add or delete in one bar of a drum clip also goes into the following bars that were the same there – up to the first bar with a variation of its own. So a beat over many bars changes in one click, and you only add or take away what differs from the bars before; the grid marks those differences. A setting of this device, not of the project.
  - Technical: ui/src/incremental.ts (localStorage switch) and editmath.carryToFollowingBars for timeline/note edits; the grid passes rhythm_toggle `following`, which the core carries over the following bars (rhythm.rs).
- **Play range: start and stop in the ruler:** so playback no longer has to start at the very beginning: right-click in the ruler at the top of the timeline and choose “Start here” or “Stop here”. Two flags mark the range and can be dragged; playback starts at the first, stops at the second and goes back to the start – with Loop on it repeats the range. Stop (Home) also goes back to the start of the range, and “Clear play range” lets the whole piece play again.
  - Technical: Ruler context menu (#rulerMenu: rangeWithStart/rangeWithStop in editmath.ts) sets the existing loop range via set_loop_range; flags drawn left of the range edges and hit-tested by the edge drag.

### Changed

- **Harmony window: chords for a melody in their own sound, a strip to drag:** at the top, “Generate harmony” writes chords that carry the melody into the chord track, in a sound you pick – pad, strings, choir, ocean, mist, organ or plucked – as one undo step. Below it, the progression is the chord clip itself, shown as a strip in which every chord is as wide as it is long: drag a chord to move it in the order, drag its right edge to make it longer or shorter (Shift: sixteenths), Delete removes it and the ones after it close up; buttons set the length from one beat to two bars. Everything shows up in the timeline at once – there is no separate progression any more. Circle of fifths, paths and cadences are folded away at the bottom.
  - Technical: harmony_place gains `sound` (HARMONY_SOUNDS in harmony.rs: kind + Charakter + Raum preset, SetTrack in the same batch); the window binds to the chord clip (selected, else at the playhead) and edits it via ui/src/chordstrip.ts (moveChord/resizeChord/removeChord, tests/unit/chordstrip.test.mjs); the insert/overwrite switch is gone (always insert).
- **Rhythm window: a pattern or a step goes into the track right away:** the draft and the “Write to track” button are gone, so the grid works the same in the window and in the timeline. Without a selected drum clip, the first pattern or step starts a clip at once – after the last clip of the drum track chosen on the right, or in a new drum track with the genre’s sound – and selects it; from then on every click edits that clip, one undo step each.
  - Technical: rhythm.ts writeNew() replaces the draft (rhythm_write without clip id, then selection); the badge reads “New”, .rh-write is gone, .rh-target only shows without a bound clip.

### Fixed

- **No save prompt after taking everything back:** after undoing every change back to the saved state – also when the intro tour takes its demo back – the project counted as unsaved, and closing asked whether to save. Now it is unchanged again; checkpoints, variants and an undo past the saved state still count as unsaved.
  - Technical: Session::history_mark hashes the current step, root, active variant, checkpoints and variant ids/names – no longer node count, next id or variant heads, which only mark the redo tail.
- **Putting a chord in no longer pulls the melody apart:** a chord put in from the harmony window made room in every track, so everything after it – the melody too – moved later and lost its place against the bars. Now only the chord track makes room; the melody and all other tracks stay where they are.
  - Technical: harmony::write_mode with insert makes room only in the target track (its clips from the position move back, a clip spanning or ending there grows) instead of in every track.

## [2026.11.28+2257] - 2026-11-28 22:57

### Added

- **Look for a new version in What's new:** when the window opens, Klangwelt looks on the server for a newer version and offers "Update now" – the installed app on a phone often stayed on an old version because it is mostly brought back from the background instead of being started anew. Only the button downloads the new version, and the open project comes along; nothing is checked in the background. *(browser only)*
  - Technical: update.ts checkForUpdate compares the server's sw.js VERSION with the running worker's (message klangwelt:version, web/sw.ts); installUpdate calls registration.update() and reloads keeping the project.
- **Scrollbar below the tracks:** the bar stands for the whole piece and its thumb for the part you see – drag it to move through time, click beside it to jump one view further, or turn the mouse wheel over it.
  - Technical: timeline.ts: .tl-hscroll over the canvas; geometry in editmath.ts hScroll (piece rounded to bars + room, always reaching the view).
- **Chords move as a whole:** chords from the Harmony window are units in the track: framed with their name, a click selects the whole chord (a second click one note), dragging moves it and its edge changes every length. Notes you played yourself become a chord with "Group as chord" in their menu; "Ungroup chord" makes them single notes again.
  - Technical: Note.chord groups notes; write_mode numbers chords per clip; harmony::chord_groups names them (HarmonyLine.groups); timeline: unit selection, drill-in, group resize, leaveChords.
- **Brass and woodwinds:** two new instruments in the Sound window, generated by Klangwelt itself: trumpet, flugelhorn, trombone, horn, tuba and big band brass; flute, clarinet, oboe, saxophone and bassoon – as starting points in the Character field. Brass gets brighter and brassier the louder you play and has a mute; woodwinds range from airy to reedy, with breath and vibrato.
  - Technical: klang-dsp: blown.rs – one voice for all winds: partials from the instrument's measured envelope, a fall above its knee (dB per kHz; the saxophone's a shelf, voicing::above; its upper partials a pulse per period that jitters, Voicing::scatter / rasp) that follows the loudness of the moment, RMS set every 16 samples, a grain instead of breath noise, brass through a tube in an arena slot; notes know their neighbours (blown::phrases → Plan gap/cut/glide_from/glide_to, wire NOTE_FIELDS 14): tongued, tongued softly, slurred. voicing.rs – a Voicing per instrument measured on recordings (trumpet, trombone, horn, tuba, flute, clarinet, oboe, alto saxophone, bassoon; flugelhorn derived), blended by the controls (wind::voiced). blown_lab.rs – measuring bench (tests only, KLANG_REF_DIR; recordings never in the repository; blown_fit finds a voicing's spectrum numbers from all notes at once, blown_texture compares held notes beyond their spectrum). wind.rs: WindVoice is the blown voice; the waveguide voices remain as render_bore to compare with. Patch::Wind (wire kind 7), InstrumentKind::Brass/Woodwind with sound::spec, character mapping, report and GM programs.
- **Chords for a melody:** the Harmony window finds the key of a melody track – the likeliest keys with how well they fit, notes outside the key, pentatonic lines, modulations bar by bar – and "Chords for the melody" writes chords that carry it into the chord track: one per chord duration, simple (I, IV, V, vi), pop, chorale or jazz, closing with a cadence. Then pick any chord and swap it for one of those that fit the melody there. The agent can do the same.
  - Technical: klang-music accompany.rs (melody_keys, harmonize: Viterbi over slots with fit + circle-of-fifths steps, fits_at); klang-app harmony.rs melody_view/accompany/melody_fit, commands melody_view/melody_accompany/melody_fit, agent tools analyze_melody/harmonize_melody; harmony.ts section "Accompany a melody".

### Changed

- **Notes dragged out of their track are deleted:** instead of landing somewhere in the track where you can't see them. While the pointer is outside the visible lanes, the notes show in red with "Release: delete"; back inside they move as usual, and Ctrl+Z brings deleted notes back.
  - Technical: timeline.ts: Drag.out from #outsideLanes (visible lanes of the row, canvas width); #deleteDraggedOut commits one setClipNotes batch.
- **Tune drum hits instead of switching drums:** on a drum track ↑ / ↓ (and "Tune" in the menu of selected hits) now make a hit higher or lower – a kick drum stays a kick drum, and the hit shows its tuning. The track's pitch tunes all drums, the expression lane offers "Tuning", and the switch "Drum kit | Pitch" now sits right in the track header.
  - Technical: Note.tune (±24 st, drums only): drums::tuned_rate generates the hit at sr·2^(−tune/12) (live voice and render_drums alike); sound::kit_tune adds the track pitch in the drum kit; wire NOTE_FIELDS 13.
- **Harmony window works live with the track:** like the beat grid in the Rhythm window: every chord you add goes straight into the track, one undo step each – no more collecting a queue and writing it. With a chord clip selected, the progression is that clip: click a chord to pick it, add the next one after it, swap it with "↻ instead of …" or remove it, and whatever you move in the track shows up at once.
  - Technical: harmony.ts: boundClip/place/replaceCurrent/pick, harmony_place + harmony_replace_chord; write_mode appends to a target clip ending at the position.

## [2026.11.22+1316] - 2026-11-22 13:16

### Added

- **Agent brings scores from the library into the project:** ask the agent for a piece from the Library – your own scores included, in the browser too – and it finds it, reads its voices and bars and takes the voices you want over as tracks, in one step that Undo reverts. Several movements can go one after another onto the same tracks.
  - Technical: New agent tools search_library, read_library_score and import_library_score (klang-app library.rs/agent.rs, same in both shells); analyze_score takes a doc; MusicXML bars are counted as printed (Score::bars).
- **Sound for several tracks at once:** pick several tracks in the track list (Ctrl+click, Shift+click) and the Sound window changes all of them that have the same instrument: fields, controls, curves and the instrument itself. Each keeps what you didn’t touch, and it is one undo step. The controls in the track headers stay each track’s own.
  - Technical: sound_field takes also: [ids] (klang-app state.rs sound_field_on); the window applies the difference with followChange (sound.ts); a batch of mergeable commands merges by its joined keys (klang-core command.rs).
- **Track groups:** pick tracks with Ctrl+click or Shift+click and put them into a group with “+ Group” or Ctrl+G. The group’s row has a level that adds to each of its tracks, plus mute and solo for all of them, and folds its tracks away. Drag a track by its icon into or out of a group. Tracks and groups have a context menu: rename, color, group, fold, delete. The agent can group tracks too.<br>
  <img src="changelog/images/track-groups.webp" alt="Track groups" width="640">
  - Technical: Project.groups and Track.group in the core (klang-core model.rs, commands addGroup/setGroup/removeGroup, setTrack group); audibility and level through Project::is_audible / track_gain_db everywhere (mix, export, stems, previews, chat context); diff and variant merge carry groups. UI: layoutRows (pianoroll.ts) for track list and timeline, groups.ts.
- **Track headers: pan and pitch can be hidden, the width adjusted:** the new button above the tracks (and the context menu of the track list) shows or hides pan and pitch in every track header. Drag the edge between the headers and the timeline to make the headers wider or narrower; a double-click brings back the default. The buttons above the tracks now sit on the left.
  - Technical: trackview.ts (localStorage), --heads-w on .workspace; the head buttons drop their labels when they don't fit (kw-tracks.tight).

### Changed

- **Shaping a sound while the song plays:** while the song plays, a change in the Sound window no longer plays the test sound on top – you hear the playing track change. Stopped, the short test sound plays as before.
  - Technical: sound.ts: autoPreview does nothing while the transport plays or records; the arrangement already follows the instrument (live voices, crossfade).

### Fixed

- **Right tempo for scores with a metronome mark:** a score marked, say, dotted half = 66 no longer plays three times too slowly in the Library: “Original” now means 198 quarters per minute, as written.
  - Technical: MusicXML: the first <sound tempo> wins over a metronome mark; a mark alone is converted by beat unit and dots (klang-music score.rs).
- **The change history stays with the project:** after switching a track to the piano roll or compact view, changing a row height or saving a project for the first time, its history, checkpoints and variants were dropped when it was opened again or the page reloaded. Now they come back. A checkpoint, a variant or an undo alone also counts as an unsaved change, so the autosave keeps it too.
  - Technical: Session::restore compares the replayed project without presentation (views, row heights, folded groups, name); the app tracks a saved history fingerprint (Session::history_mark) for "unsaved" and the recovery copy (klang-core session.rs, klang-app state.rs/autosave.rs).

## [2026.11.21+2051] - 2026-11-21 20:51

### Fixed

- **New versions show up at once:** after an update, Klangwelt in the browser and as an installed app no longer starts once more in the old version. If you haven't touched anything yet, it switches to the new one at once; otherwise a note offers “Reload” – your project comes along either way. This also lets the browser install the app again where it saw no manifest. *(browser only)*
  - Technical: web/host.ts reports a worker taking over from an earlier one, update.ts reloads through autosave.ts reloadKeepingProject (shared with the language switch) or shows a note; sw.ts installs with cache: "reload" so no file comes from the browser's HTTP cache.

## [2026.11.21+1959] - 2026-11-21 19:59

### Added

- **Klangwelt on GitHub:** The gear menu leads to the project page: source code, releases, questions and ideas.
  - Technical: The desktop app opens it in the system's browser (open_url in lib.rs, https only).
- **Interface size:** A slider in the gear menu (Display) makes everything smaller or larger, from 40 to 200 %: smaller shows more at once, on a phone with a stylus for example. Remembered on each device; in a browser on a computer its own zoom does that (Ctrl + and Ctrl −).<br>
  <img src="changelog/images/interface-size.webp" alt="Interface size" width="412">
  - Technical: Page zoom, not CSS zoom, so hit tests stay right: the webview's zoom on the desktop (lib.rs, applied before the window shows), the viewport meta on phones and tablets (web/viewport.ts, boot.ts).
- **Spacing: tight, normal, airy:** In the gear menu (Display) the gaps between the windows, the tab bars, the toolbar and the margins become narrower or wider, at once and on each device.<br>
  <img src="changelog/images/layout-spacing.webp" alt="Spacing: tight, normal, airy" width="640">
  - Technical: CSS custom properties under html[data-density]; dock.ts reads --dk-gutter and --dk-inset for the minimum sizes.

### Changed

- **Installed app in full screen:** On Android, Klangwelt installed from the browser opens without the status and navigation bar; the toolbar keeps clear of a notch. Already installed? Remove it and install it again once. *(browser only)*
  - Technical: Manifest display: fullscreen (falls back to standalone on iOS and desktop); #app pads env(safe-area-inset-top), iOS status bar black-translucent.
- **Language in the gear menu:** One entry shows the current language with its flag and opens the list – with the mouse, the keyboard or a finger.

### Internal

- **Test runs clean up their temp folders:** the end-to-end harnesses end Edge or the app with its whole process tree before removing their temp folder, and sweep folders that killed runs left behind in %TEMP% on the next start.
  - Technical: tests/tempdirs.mjs, shared by tests/web/harness.mjs and the desktop app's tests/e2e/harness.mjs.

## [2026.11.21+1746] - 2026-11-21 17:46

### Added

- **Save automatically:** every minute by default, adjustable in the gear menu. A project without a name goes into a recovery copy that comes back after a crash.
  - Technical: Core command project_autosave; the recovery copy lives next to the settings file (desktop) or in OPFS (browser).
- **History window:** every edit step with its key figures; a click jumps back to it. Checkpoints name a step, and editing after an undo starts a variant instead of losing the later steps.<br>
  <img src="changelog/images/history-window.webp" alt="History window" width="640">
  - Technical: The undo history is a tree (klang-core history.rs), saved in the project file as historie.json.
- **Install as an app:** The browser version can be installed as an app, on phones too, and then starts offline. *(browser only)*
  - Technical: Web app manifest and icons (scripts/icons.mjs renders them with a headless Edge).
- **Open a project file:** “Choose file…” in the Open dialog loads a .klangwelt file through the system's file picker.
  - Technical: New shell command project_pick: the native dialog on the desktop, an <input type=file> in the browser.
- **Drums play every note:** off the drum keys a tuned drum sounds at the note's pitch. In the Sound window, “Keys: drum kit | pitch” turns every key into a tuned drum.<br>
  <img src="changelog/images/tuned-drums.webp" alt="Drums play every note" width="640">
  - Technical: voice_for picks the tuned drum by pitch range; the keys switch travels to the AudioWorklet as the patch's 17th number.
- **What's new:** the gear menu lists the changes of each version, bigger features with a screenshot, and after an update a note points to them.<br>
  <img src="changelog/images/whats-new.webp" alt="What's new" width="600">
  - Technical: Data from changelog/ built into ui/dist/changelog/<lang>.js with the screenshots from changelog/images/ (taken from the English UI by tests/web/changelog-shots.mjs); the last version seen is kept in localStorage.
- **Combine variants (History window → Combine…):** a timeline shows per track which bars each variant changed; choose per section which version goes into a new variant, decide where two variants clash, and listen before combining.<br>
  <img src="changelog/images/combine-variants.webp" alt="Combine variants (History window → Combine…)" width="640">
  - Technical: Three-way merge against the variants' common origin (klang-core merge.rs): bar-rounded segments per track, conflicts only where contents differ, one undoable step in a new variant.
- **The agent can use the change history:** it sets a checkpoint before a bigger change, tries ideas in variants, jumps back to any step and combines variants – where two variants clash, it sees the notes of both and has to decide.
  - Technical: MCP tools history, checkpoint, goto, variant_new/switch/list and combine {base, others, choices, dryRun} in klang-app agent.rs; open conflicts come back with their options instead of an error.
- **Smoothing notes from recordings:** when a recording becomes notes, unusually short fragments (scoops, octave slips, vibrato swings) go into the note next to them and a held note split in two becomes one again – a louder or accented note stays apart. Choose the strength in the gear menu or the analysis window; selected notes or a whole note clip can be smoothed afterwards with a right-click → Smooth.<br>
  <img src="changelog/images/smooth-notes-from-recordings.webp" alt="Smoothing notes from recordings" width="640">
  - Technical: klang_core::smooth (plan/smooth_notes), AnalyzedNote.new_attack from expression::new_attacks; audio_to_notes/create_melody_track take smooth (off|light|medium|strong, default medium), new command and MCP tool smooth_notes.
- **Several voices at once:** next to the analysis of one line there is now "Several voices" for a choir, a piano or guitar with bass. It finds how many voices a recording has (or takes the number you choose), shows each voice in its color – live while recording, too – and converts the recording into one instrument track per voice.<br>
  <img src="changelog/images/several-voices-analysis.webp" alt="Several voices at once" width="640">
  - Technical: klang_dsp::poly (STFT, HPSS, whitening, iterative harmonic subtraction, per-pitch Viterbi, voice count and assignment) carried over from the LED light organ analysis; klang-app voices.rs (analyze_voices, audio_to_voices, LiveVoices/record_live_voices); audio_to_notes/create_melody_track/record_start take mode and voices; MCP analyze_clip and audio_to_notes take mode 'poly'.

### Changed

- **The File menu is shorter:** in the browser, downloading the project file is part of “Save as…”, and an empty project offers “Load demo”.
- **Switching the language:** Klangwelt reloads in the new language with the open project, unsaved changes included.
- **Playback stops at the end:** Playback stops where the piece ends instead of running a bar into silence; the notes ring out, typed notes go on at the end, and Play there starts from the beginning.
  - Technical: SongEnd gives the stop point (engine.endBeats); the renderer decides on Play whether to start over.

### Fixed

- **No overwriting on import:** A project file brought into the browser no longer overwrites a stored project of the same name; it gets “-2”, “-3” and so on. *(browser only)*

### Internal

- **GitHub account:** links point to the new account detlev-funke.
- **Releases:** one JSON file per change in changelog/; `npm run changelog -- release` makes a release named after its date and time and tags it, and a pushed tag becomes a GitHub release (the desktop app's with the .exe).
- **Pages workflow:** actions on Node 24.

## 2026.11.16+0845 - 2026-11-16 08:45

### Added

- **Usable on phones and tablets:** a compact window view, two fingers pan and zoom, a long press opens the context menu, a double tap adds a note.<br>
  <img src="changelog/images/phones-and-tablets.webp" alt="Usable on phones and tablets" width="390">
- **The toolbar fits every window width:** what has no room moves into the “⋯” menu, and the gear always stays.
- **Dynamics and articulation from recordings:** The recording analysis detects dynamics, accents and sforzati, staccato and legato, and carries them into the notes.
  - Technical: Velocity from the note's level relative to the recording; accents as a higher velocity and a brighter attack.
- **Flags in the language menu:** each language is shown with its flag.
  - Technical: Inline SVG (ui/src/flags.ts), because emoji flags show up as letters on Windows.

### Changed

- **Export is in the File menu (Ctrl+E):** Save is a disk with a dot for unsaved changes, and the project name has more room.

### Fixed

- **Track header bar:** The bar above the track headers no longer cuts off “+ Instrument” in any language.

## 2026.11.15+2036 - 2026-11-15 20:36

### Added

- **Live analysis while recording:** the note you sing or play, the level, the key and the tempo as they come in.<br>
  <img src="changelog/images/live-analysis.webp" alt="Live analysis while recording" width="640">

### Internal

- **README:** the browser version has the score library too.

## 2026.11.14+2315 - 2026-11-14 23:15

### Added

- **The first version:** Klangwelt in the browser and as a desktop app, both with the same core: tracks and notes, a sound workshop, rhythm and song, harmony, fugue, recording with melody detection, and export.
  - Technical: Rust core with its own DSP, TypeScript UI without runtime libraries, Tauri 2 shell; the browser runs the core as WebAssembly.
- **Seven languages:** English, German, French, Italian, Spanish, Dutch and Polish. Klangwelt follows the system language, and the gear menu switches it.
  - Technical: Keys are the English texts, dictionaries in ui/src/i18n/; the core's messages follow through set_language.
- **The score library in the browser too:** more than 76,000 free scores, searchable by title, composer or melody.
  - Technical: KWIX04 index read by HTTP range from Zenodo; package builder for own scores.
- **Note entry:** a double-click adds a note, and notes can be typed on the keyboard, with Shift for chords.
- **Note clips play live:** when playback can't keep up, they are prepared in the background.
  - Technical: Pre-rendering in the background under load.
- **Tools for AI agents:** an agent can reserve tasks from the chat, show a preview, stop, and work in batches.
  - Technical: MCP tools: reserve, peek, stop, revision, placeholders, batch, compact notes.

### Changed

- **Metronome off at first:** The metronome is off by default and stays silent at the start of a recording; switched on, it can be heard.

### Internal

- **libopus:** the bundled libopus is marked as vendored code.
- **English sources:** source code comments, agent texts and test titles are in English.
- **README:** screenshots of the overview, piano roll, bass sound fields and circle of fifths.

[2026.12.8+1246]: https://github.com/detlev-funke/klangwelt/releases/tag/v2026.12.8%2B1246
[2026.11.28+2257]: https://github.com/detlev-funke/klangwelt/releases/tag/v2026.11.28%2B2257
[2026.11.22+1316]: https://github.com/detlev-funke/klangwelt/releases/tag/v2026.11.22%2B1316
[2026.11.21+2051]: https://github.com/detlev-funke/klangwelt/releases/tag/v2026.11.21%2B2051
[2026.11.21+1959]: https://github.com/detlev-funke/klangwelt/releases/tag/v2026.11.21%2B1959
[2026.11.21+1746]: https://github.com/detlev-funke/klangwelt/releases/tag/v2026.11.21%2B1746

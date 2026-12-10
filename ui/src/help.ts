// Context help: detailed texts on the controls. For an element,
// the entry whose selector matches the element itself or the nearest
// ancestor applies (the deepest wins). If an entry is missing, the
// help window at least shows the tooltip (title) and the window's entry.

import { t } from "./i18n.js";
import { keyLabel } from "./noteinput.js";

export interface HelpTopic {
  title: string;
  /** Paragraphs; simple emphasis with **bold**. */
  text: string[];
  /** Keys and mouse gestures: [key, effect]. */
  keys?: [string, string][];
}

/** Full explanations of two gear-menu settings: here in the help window, in the menu as tooltip and behind ⓘ. */
export const AUTOSAVE_HELP = () =>
  t("Only when something changed, and only after playback or recording. A project without a name goes into a recovery copy. Earlier states stay in the change history.");
export const SMOOTH_HELP = () =>
  t("When a recording becomes notes, unusually short fragments go into the note next to them and a held note split in two becomes one again. Selected notes can be smoothed afterwards with a right-click.");

type Entry = { sel: string; topic: HelpTopic | ((el: Element, x: number, y: number) => HelpTopic) };

const RULER_H = 32;

const ruler: HelpTopic = {
  title: t("Ruler"),
  text: [
    t("Bars and beats of the timeline. Dragging moves the view, a click sets the playback position."),
    t("With Shift or Ctrl you select a **time range**: Space then plays exactly that (looped if loop is on), the export can write just that range, and the agent is told about it with every message."),
    t("A right-click in the ruler sets this **play range** without dragging: **Start here** and **Stop here**. Playback starts at the flag ▶ and stops at ■ (Stop goes back to ▶) – drag a flag to move it."),
    t("**Del** deletes the selected time range from all tracks: everything after it moves up, clips crossing the edges are split or shortened (recordings too) – a single undo step."),
    t("When harmony is shown, the lower band displays the chords in the colors of their mood – red edges are harmonic breaks."),
  ],
  keys: [
    [t("Drag"), t("Move the view")],
    [t("Click"), t("Set playback position")],
    [t("Shift/Ctrl + drag"), t("Select a time range (Alt: off grid)")],
    [t("Drag edge"), t("Adjust the time range")],
    [t("Shift + click"), t("Clear the time range")],
    [t("Del"), t("Delete the time range from all tracks (the rest moves up)")],
    [t("Right-click"), t("Menu: start here, stop here, delete time range, clear")],
  ],
};

const lanes: HelpTopic = {
  title: t("Timeline"),
  text: [
    t("The clips of all tracks over time. Dragging clips moves them (they snap to beats), the right edge changes the length – if notes would lie after the new end, you are asked first; a recording only gets shorter, it is cut there."),
    t("In an instrument track's **piano roll** you edit the notes directly: Alt+click adds a note, dragging moves the selection, the right edge changes the length. Right-click on selected notes: **quantize** (1/4, 1/8, 1/16 or the view grid – starts only, or start and length), transpose, delete."),
    t("A **double-click** on an empty lane of the piano roll also adds a note there – on the grid, as long as the note you set last. Next to a clip the clip grows by whole bars; a track without a note clip gets one."),
    t("With the **keyboard entry** switch in the track header you type notes: the letter keys play the visible octave like a piano and add the note at the violet mark."),
    t("Just drag audio files (WAV, AIFF, FLAC, Opus) here: each becomes an audio track with a clip starting at the spot under the mouse – dropped onto an audio track, the first file lands in it. Klangwelt can't read MP3 and AAC yet."),
    t("Recordings and inserted audio files have a **♪ → Notes** button: it creates the detected pitches as a melody track below. Right-click also offers a **rhythm track** (hits as kick, snare, hi-hat)."),
    t("Pitch detection breaks a sung or played line into more notes than were played. **Smoothing** puts them back together: unusually short fragments go into the note next to them, a held note split in two becomes one again – a louder or accented note stays apart. It happens when a recording becomes notes (strength in the gear menu and the analysis window), and afterwards with a right-click on selected notes or a note clip → **Smooth**."),
    t("**Several voices** at once – a choir, a piano, guitar with bass: choose \"Several voices\" in the analysis window, or right-click a recording → **Convert to voice tracks**. It finds how many voices there are (Auto) or takes the number you choose, shows each voice in its color – live while recording, too – and makes one instrument track per voice."),
  ],
  keys: [
    [t("Ctrl + mouse wheel"), t("zoom")],
    [t("Shift + mouse wheel"), t("scroll horizontally")],
    [t("Shift while dragging"), t("off grid")],
    [t("Alt + click"), t("Add note (drag: length)")],
    [t("Double-click in the piano roll"), t("Add note")],
    [t("Double-click (empty space)"), t("new note clip")],
    [t("Double-click on audio"), t("Open analysis")],
    [t("Del"), t("Delete selection – after selecting a time range: remove it from all tracks")],
    ["↑ / ↓", t("move selected notes by a semitone (Shift: octave)")],
    [t("Ctrl + C"), t("Copy the selected notes (a chord as a whole), the time range or the clip")],
    [t("Ctrl + V"), t("Paste right after the copy – again and again; after a click into a track or the ruler: there")],
    [t("Ctrl + Shift + V"), t("Paste several times in a row (asks how many)")],
    [t("Right-click"), t("Menu: quantize, transpose, convert, delete")],
    [t("Drag a file in"), t("Insert an audio file as a track")],
  ],
};

const panelTopics: Record<string, HelpTopic> = {
  spuren: {
    title: t("Tracks"),
    text: [
      t("The main window: track headers on the left, the timeline on the right. Audio tracks contain recordings, instrument tracks contain notes played by a sound generator from the sound workshop."),
      t("In the header at the top you create new tracks and show the harmony."),
    ],
  },
  clip: {
    title: t("\"Clip\" window"),
    text: [
      t("Properties of the selected clip. For audio: source tempo and sync (it then plays at the project tempo), detect tempo, analyze, turn the melody into an instrument track."),
      t("For notes: the **performance markings** – dynamics pp … ff, crescendo, accent, staccato, legato, vibrato, brightness, scoop. They apply to the selected notes or, with nothing selected, to all of them."),
    ],
  },
  analyse: {
    title: t("\"Analysis\" window"),
    text: [
      t("What's inside a recording: pitch curve, detected notes, tempo and key. Opens with \"Analyze\" in the Clip window or by double-clicking an audio clip."),
      t("The detected melody can be turned into notes and searched for in the library."),
    ],
  },
  klang: {
    title: t("Sound workshop (\"Sound\")"),
    text: [
      t("The sound of the selected instrument track. At the top the instrument (pluck, organ, harpsichord, bass, synth, drums), below it three **fields**: character, timbre and space. A dot in a field or a named starting point sets only that field's controls."),
      t("**Fine-tuning** has every control individually, with the measurements on the right. Under **My sounds** you save settings for all projects."),
    ],
  },
  rhythmus: {
    title: t("\"Rhythm\" window"),
    text: [
      t("Drum patterns of typical genres and a step grid: one row per drum, 16 sixteenths per bar. Without a selected drum clip, the first pattern or step starts one in the drum track chosen on the right (or in a new track with the genre's sound); with a clip selected, every click edits that clip."),
    ],
  },
  song: {
    title: t("\"Song\" window"),
    text: [
      t("Complete pieces from templates (Trance, Ambient, Deep House, Synthwave, Lo-Fi). The mini editor shows the structure: columns are sections, rows are roles (pad, arpeggio, bass…), each cell is off, sparse or full."),
      t("**Generate song** writes the tracks; generating again replaces them – so you can quickly try out different structures."),
    ],
  },
  historie: {
    title: t("\"History\" window"),
    text: [
      t("Every change to the project as a table: when, what and where (tracks, bars), and the project's key figures afterwards – notes, length, tracks, clips, tempo and key. Changed figures are highlighted."),
      t("A **click on a row** goes back to that state; the later rows stay and can be redone (Ctrl+Y or a click). The history is saved in the project file."),
      t("A **checkpoint** names the current state. A **variant** is a branch: start one with \"New variant\" or ⑂ in a row, and the following changes go into it while the other variants stay as they are. The chips above the table switch between them."),
      t("Editing after going back keeps the later steps too: they appear as a dashed ⑂ chip in the row and come back as a variant with a click."),
      t("**Combine…** brings variants together: it compares them with their common origin and shows per track which bars each one changed. Choose per section (or on the ruler for all tracks) which version goes into the result; sections two variants changed differently are marked red and have to be decided. **Listen** plays the result first, **Combine** creates it as a new variant."),
    ],
    keys: [[t("Click on a row"), t("Go to that state")], [t("Ctrl+Z / Ctrl+Y"), t("One step back / forward")], [t("Double-click a variant"), t("Rename, delete")]],
  },
  bibliothek: {
    title: t("\"Library\" window"),
    text: [
      t("Scores (MusicXML, Kern…) to search and listen to. A library is an index; the active one is searched. Get packs like Bach chorales or PDMX via \"Download\", your own files via \"Add\"."),
      t("Melody search finds pieces from notes or a sung recording. Below, the notes of the selected score with their own timeline."),
    ],
  },
  fuge: {
    title: t("\"Fugue\" window"),
    text: [
      t("Tools for fugue and counterpoint: answer (real or tonal), transformations (inversion, retrograde, augmentation…), strettos, countersubjects and a complete fugue plan for 2–4 voices. The subject is a note clip."),
      t("The **counterpoint checker** finds parallels, voice crossings and unprepared dissonances and marks them in the timeline."),
    ],
  },
  harmonie: {
    title: t("Harmony (circle of fifths)"),
    text: [
      t("Harmony for a melody and chord progressions of your own. At the top, **Generate harmony** finds chords that carry the melody (style simple … jazz, one per chord length) and writes them into the chord track in a sound of their own – a pad, strings, choir or another soundscape."),
      t("The progression is the chord clip itself – the selected one, otherwise the one in the chord track at the playhead – as a strip in which every chord is as wide as it is long. A click picks a chord, dragging moves it in the order, its right edge makes it longer or shorter; the chords after it follow. Every change is one undo step and shows up in the timeline at once."),
      t("Suggestions: a click plays the transition, a double-click puts it in after the picked chord – the chord track makes room, nothing else moves. Folded away at the bottom, **Circle of fifths, paths and cadences**: the circle (major outside, minor in the middle, diminished inside, the best continuations with rank and arrows in the colors of their mood), paths to a cadence and cadence templates."),
    ],
    keys: [[t("Drag a chord"), t("move it in the progression")], [t("Drag its right edge"), t("longer or shorter (Shift: in sixteenths)")], [t("Delete"), t("remove the picked chord – the ones after it close up")]],
  },
  agent: {
    title: t("\"Agent\" window"),
    text: [
      t("Tasks for a connected AI agent (e.g. Claude Code via MCP). Every message includes the current state: which tracks are audible, muted or soloed and which time range is selected – so \"make this part quieter\" works."),
      t("The top explains how to connect the agent and make it listen."),
      t("Each task shows its number and who took it (\"claimed by …\"). If the agent doesn't confirm a task within a minute, it's offered again – nothing gets lost. **Stop** at a task (or the message \"Stop\", \"Stop #3\") cancels it if nobody has picked it up yet, otherwise the agent is told with its next tool call."),
      t("In the browser version an agent connects through a browser tool: \"Claude in Chrome\", or Playwright MCP with the \"Playwright MCP Bridge\" extension (also in Vivaldi, Brave or Edge)."),
    ],
    keys: [[t("Enter"), t("send")], [t("Shift + Enter"), t("new line")]],
  },
  raum: {
    title: t("\"Room\" window"),
    text: [
      t("The tracks as players of an orchestra in a hall, and the listener – a head with a stereo microphone at its ears – on the conductor's podium. With **room sound** on, where a track sits decides how it sounds: left or right by its angle to the head, quieter and with more reverb the farther away, and the ear turned away hears it a fraction of a millisecond later. The track's own pan then rests."),
      t("**Drag** a player or the head to move it, **Shift+drag** changes its height; the knob in front of the head turns it. A **click** on a player mutes or unmutes its track and selects it – \"Edit\" opens its sound or clip. Tracks outside the room wait in the bar at the bottom: drag one into the room, or a player onto the bar to take it out."),
      t("On the **desk** in front of the podium lie all tracks together as a score, with the playhead; a click on a row selects that track and moves the playhead there. Every move is one undo step, and the places are saved in the project."),
    ],
    keys: [[t("Drag"), t("move a player or the head")], [t("Shift + drag"), t("height")], [t("Click on a player"), t("mute / unmute and select")], [t("Drag the empty room"), t("turn the view")], [t("Right button or Shift on the empty room"), t("shift the view")], [t("Mouse wheel"), t("zoom")]],
  },
  hilfe: {
    title: t("Help"),
    text: [t("Point at something with the mouse – this shows what it does. **F1** pins the text (lock icon); pressing F1 again on the same element releases it.")],
  },
};

const ENTRIES: Entry[] = [
  // ------------------------------------------------ Top bar
  { sel: "kw-transport .brand", topic: { title: "Klangwelt", text: [t("Make music, record, detect and design sounds – all in one program. The **intro tour** on the page of an empty project shows all the windows.")] } },
  { sel: "[data-help=datei]", topic: { title: t("\"File\" menu"), text: [t("New project, Open, Save as and Export. Projects are stored in Documents/Klangwelt/Projekte; \"Choose file…\" in the Open dialog loads a .klangwelt file from anywhere. A .klangwelt file contains everything, including the recordings.")], keys: [[t("Ctrl+N"), t("new")], [t("Ctrl+O"), t("open")], [t("Ctrl+Shift+S"), t("save as")]] } },
  { sel: ".save-btn", topic: { title: t("Save"), text: [t("Saves the project to its file; the first time, Klangwelt asks for a name. A dot on the button and \"•\" after the name indicate unsaved changes.")], keys: [[t("Ctrl+S"), t("save")]] } },
  { sel: ".mi-export", topic: { title: t("Export"), text: [t("Writes the piece to a file – exactly as it sounds (muted tracks are left out, solo applies):"), t("**WAV** uncompressed · **FLAC** losslessly compressed · **Opus** small for your phone (selectable bitrate, default 160 kbit/s) · **Stems** one WAV per track · **MIDI** notes only."), t("If a time range is selected, the export can write just that. Location: Music/Klangwelt/Exporte.")], keys: [[t("Ctrl+E"), t("Export dialog")]] } },
  { sel: ".proj-name", topic: { title: t("Project name"), text: [t("Name of the project file; \"•\" means unsaved changes. Hover to see the full path in the tooltip.")] } },
  { sel: "kw-transport .btn.big.rec", topic: { title: t("Record"), text: [t("Records from the microphone and creates the recording as an audio clip. Afterwards you can analyze it, detect its tempo or turn the melody into notes.")], keys: [["R", t("Start / stop recording")]] } },
  { sel: "kw-transport .btn.big.primary", topic: { title: t("Playback"), text: [t("Plays or pauses. If a time range is selected in the timeline, it plays exactly that – looped if loop is on. Without a selection, it stops right at the end of the piece and the playhead stays there, so keyboard entry goes on at that spot; Play from the end starts again at the beginning.")], keys: [[t("Space"), t("Play / pause")]] } },
  { sel: "kw-transport .btn.big", topic: { title: t("Stop"), text: [t("Stops and resets the playback position and the view to the start.")], keys: [[t("Enter / Home"), t("Stop")]] } },
  { sel: "kw-transport .lcd", topic: { title: t("Position"), text: [t("Top: bar.beat.sixteenth, bottom: the time in minutes and seconds.")] } },
  { sel: "[data-help=tempo]", topic: { title: t("Tempo"), text: [t("Project tempo in beats per minute (BPM). Instrument tracks follow immediately; audio clips with \"Sync\" are stretched without changing their pitch.")] } },
  { sel: "[data-help=takt]", topic: { title: t("Time signature"), text: [t("The project's time signature (e.g. 4/4). It determines bar lines, grid and metronome.")] } },
  { sel: "[data-help=metronom]", topic: { title: t("Metronome"), text: [t("A click on every beat, accented on the one. Klangwelt remembers the setting until the next start.")] } },
  { sel: "[data-help=wiederholen]", topic: { title: t("Loop"), text: [t("Plays in a loop: the selected time range or, without a selection, the whole piece (rounded up to whole bars).")], keys: [["L", t("Loop on/off")]] } },
  { sel: "[data-help=rueckgaengig]", topic: { title: t("Undo"), text: [t("Takes back the last step – including changes made by the agent. The tooltip names the step.")], keys: [[t("Ctrl+Z"), t("undo")]] } },
  { sel: "[data-help=wiederherstellen]", topic: { title: t("Redo"), text: [t("Brings back an undone step.")], keys: [[t("Ctrl+Y / Ctrl+Shift+Z"), t("redo")]] } },
  { sel: "[data-help=fenster]", topic: { title: t("Windows"), text: [t("Shows and hides windows and resets the layout. Drag a window by its tab to move it elsewhere: dock it, group it as a tab or let it float freely.")] } },
  { sel: "[data-help=einstellungen-autosave]", topic: () => ({ title: t("Save automatically"), text: [AUTOSAVE_HELP()] }) },
  { sel: "[data-help=einstellungen-glaetten]", topic: () => ({ title: t("Smooth notes from recordings"), text: [SMOOTH_HELP()] }) },
  { sel: "[data-help=einstellungen]", topic: { title: t("Settings"), text: [t("Basic settings, e.g. the pitch axis: low notes at the top (like a piano turned sideways) or high notes at the top (like in sheet music)."), t("Save automatically: every few minutes a project with a file is saved into it, a project without a name into a recovery copy that comes back after a crash. \"Off\" saves only when you say so."), t("What's new lists the changes of every version; after an update a dot on the gear points to it.")] } },
  { sel: "canvas.meter", topic: { title: t("Level"), text: [t("Output on top, microphone below. Red means too loud – lower the track levels.")] } },
  { sel: ".chip.agent", topic: { title: t("Agent"), text: [
    t("Shows whether an AI agent (e.g. Claude Code) is connected to Klangwelt:"),
    t("**Agent listening** – it picks up tasks from the chat right away. **Agent working on #n** – a task is in progress, or the agent called a tool within the last minute. **Agent ready** – an agent is connected but quiet. **No agent connected** – nothing for more than a minute; the app's endpoint is waiting. **Agent off** – the endpoint couldn't start."),
    t("A click opens the agent chat with the prompt for connecting: copy it, paste it into Claude Code, done."),
  ] } },
  { sel: "[data-help=ausgabegeraet]", topic: { title: t("Output device"), text: [
    t("The device Klangwelt plays through (speakers, headphones, audio interface) and its sample rate."),
    t("A click opens the list: **System default** follows the default device of Windows or macOS, below it are all devices. The choice takes effect immediately – playback in progress continues on the new device – and also applies the next time you start. If the chosen device isn't connected then, Klangwelt plays through the system default and briefly lets you know."),
    t("Without a device, Klangwelt keeps running without sound."),
  ] } },
  { sel: "[data-help=aufnahmegeraet]", topic: { title: t("Recording device"), text: [
    t("The microphone for recordings and for singing melodies into the library search. A click opens the list: **System default** or a specific device (e.g. a USB microphone or audio interface)."),
    t("The choice applies from the next recording on and also after a restart; it can't be changed during a recording."),
  ] } },

  // ------------------------------------------------ Tracks
  { sel: ".harmony-toggle", topic: { title: t("Harmony in the timeline"), text: [t("Shows a band of chords in the ruler, colored by their mood (resolving, tense, surprising …). Red edges mark harmonic breaks – out-of-key chords without an explanation, or tritone leaps. The band also appears while you're working in the Harmony window.")] } },
  { sel: "[data-help=neue-audiospur]", topic: { title: t("Audio track"), text: [t("New track for recordings. Start recording with R or the red button at the top.")] } },
  { sel: "[data-help=neue-instrumentspur]", topic: { title: t("Instrument track"), text: [t("New track with an instrument and a short pattern: pluck, organ, harpsichord, bass, synth or drums. Shape the sound in the \"Sound\" window.")] } },
  { sel: ".tracks-head", topic: panelTopics.spuren },
  { sel: ".track-row input.text", topic: { title: t("Track name"), text: [t("Click and type to rename the track; Enter confirms. The agent refers to tracks by name and ID.")] } },
  { sel: ".track-row .toggle.m", topic: { title: t("Mute (M)"), text: [t("Mutes the track. Muted tracks are also left out of the export; the agent knows which ones are muted.")] } },
  { sel: ".track-row .toggle.s", topic: { title: t("Solo (S)"), text: [t("Only solo tracks are audible – several at once, too. Also applies to the export.")] } },
  { sel: ".track-row .toggle.convert", topic: { title: t("Convert to notes"), text: [t("Appears on audio tracks in pitch view: creates the detected notes of all the track's clips as a melody track directly below – quantized to sixteenths, low registers as a bass track. One undo step."), t("For drum recordings: right-click the clip → \"Convert to rhythm track\" (kick, snare, hi-hat)."), t("Before that, the melody is smoothed (strength in the gear menu or the analysis window): short fragments and a held note split in two are merged.")] } },
  { sel: ".track-row .toggle.v.x", topic: { title: t("Expression lane"), text: [t("Shows a lane for expression below the notes: velocity, vibrato, brightness or bend per note. Drag values or paint across several notes; Shift draws a straight line (crescendo), double-click resets.")] } },
  { sel: ".track-row .toggle.v", topic: { title: t("View"), text: [t("Switches between a compact row and the piano roll. In the piano roll, audio tracks show what the analysis detects.")] } },
  { sel: ".track-row .stepper", topic: { title: t("Pitch"), text: [t("Shifts the track in semitones (−24 … +24). For audio the tempo stays the same; the shift is included in the export and in MIDI.")] } },
  { sel: "[data-help=pegel]", topic: { title: t("Level"), text: [t("Track volume in dB (−60 … +6). Double-click sets 0 dB.")] } },
  { sel: "[data-help=panorama]", topic: { title: t("Pan"), text: [t("Position in the stereo field, from left to right. Double-click centers it.")] } },
  { sel: ".track-row canvas.keys", topic: { title: t("Keyboard"), text: [t("A piano rotated by 90°: click plays a note. Change the pitch axis (low or high notes at the top) in the gear menu."), t("With keyboard entry on, a click adds the note at the violet mark – like the letter keys shown on the piano."), t("With the playhead at the end of the piece, a click appends the note there in the length chosen next to the piano, and the playhead moves on behind it – so you can play a melody in note by note. Shift+click adds to the note before (chord).")], keys: [[t("Mouse wheel"), t("scroll pitch range")], [t("Ctrl + mouse wheel"), t("zoom")], [t("Double-click"), t("fit")]] } },
  {
    sel: ".track-row .entry-switch",
    // a function: the letters of the octave keys come from the keyboard layout (arrives later)
    topic: () => ({
      title: t("Keyboard entry"),
      text: [
        t("Type notes instead of drawing them. While the switch is on, the letter keys play the octave visible in the piano roll – the middle letter row are the white keys, the row above the black ones; the piano shows each key's letter. Every note lands at the **violet mark** in the timeline, which then moves on by one grid step (the grid follows the zoom)."),
        t("Hold **Shift** to stay in place: that's how you type chords. A click on a key of the piano works like its letter. Each note is its own undo step."),
        t("With a note length chosen next to the piano, every note gets that length and the mark moves on by it (digit keys 1–6, \".\" dotted, \",\" triplet, 0 back to Auto)."),
        t("The mark starts at the playhead or at the selected time range; a click into the piano roll or the ruler moves it."),
        t("While the mode is on, the letter keys don't trigger their usual shortcuts (L loop, R record); Space and the Ctrl shortcuts (undo, save …) still work."),
      ],
      keys: [
        [t("Letter keys"), t("Add a note and move on")],
        [t("Shift + letter"), t("Add a note, stay in place (chord)")],
        [t("Click on the piano"), t("Add this note")],
        [`${keyLabel("KeyZ")} / ${keyLabel("KeyX")}`, t("Octave down / up")],
        ["← / →", t("Move the mark one step (Shift: one bar)")],
        [t("Backspace"), t("One step back, delete the notes there")],
        [t("Esc"), t("End keyboard entry")],
      ],
    }),
  },
  { sel: ".track-row .expr-select", topic: { title: t("Expression type"), text: [t("What the expression lane shows: velocity (loudness), vibrato, brightness or bend (scoop).")] } },
  { sel: ".track-row", topic: { title: t("Track header"), text: [t("A track's name, mute/solo, view, level, pan and pitch. Drag the line between two tracks to change the height (double-click: default).")] } },
  { sel: "kw-timeline canvas", topic: (el, _x, y) => (y - el.getBoundingClientRect().top < RULER_H ? ruler : lanes) },
  { sel: ".empty-hint .song-start", topic: { title: t("Start with a song"), text: [t("Creates a complete piece from a template (Trance, Ambient, Deep House, Synthwave, Lo-Fi). Keep shaping its structure in the \"Song\" window.")] } },
  { sel: ".empty-hint .beat-start", topic: { title: t("Start with a beat"), text: [t("Creates a drum track with four bars of a genre pattern and adopts its tempo and sound. Keep editing it in the \"Rhythm\" window.")] } },
  { sel: ".empty-hint .intro-btn", topic: { title: t("Intro tour"), text: [t("A tour of all windows: highlighted step by step, with notes on the most important features. Quit anytime with Esc.")] } },
  { sel: ".empty-hint", topic: { title: t("Empty project"), text: [t("Load the demo, start with a song or beat, add a track or record right away. The intro tour shows you all the windows.")] } },
  { sel: "kw-timeline", topic: lanes },

  // ------------------------------------------------ Clip
  { sel: "kw-panel[tab=clip] .mark.dyn", topic: { title: t("Dynamics"), text: [t("Sets the velocity of the selected notes (no selection: all notes in the clip): pp 32, p 48, mp 64, mf 80, f 100, ff 120.")] } },
  { sel: "kw-panel[tab=clip] .mark", topic: { title: t("Expression marks"), text: [t("Crescendo/Decrescendo, Accent (+25), Staccato (half length), Legato (up to the next note), Vibrato, Brighter/Darker, Scoop and Neutral – for the selected notes or all of them.")] } },
  { sel: "kw-panel[tab=clip] input[type=range]", topic: { title: t("Expression sliders"), text: [t("Show the average of the selected notes; dragging sets all of them to that value (one undo step).")] } },

  // ------------------------------------------------ Sound
  { sel: "kw-panel[tab=klang] .snd-kinds", topic: { title: t("Instrument"), text: [t("Changes the track's instrument. The notes stay; the sound starts from the instrument's starting point.")] } },
  { sel: "kw-panel[tab=klang] .snd-mark", topic: { title: t("Starting point"), text: [t("Named point in the field – a click sets this field's controls; the other fields stay untouched.")] } },
  { sel: "kw-panel[tab=klang] .snd-field[data-field=charakter]", topic: { title: t("\"Character\" field"), text: [t("Each instrument has its own axes (for drums, e.g. crisp → powerful and simple → complex). A point here sets many of the instrument's controls at once.")] } },
  { sel: "kw-panel[tab=klang] .snd-field[data-field=farbe]", topic: { title: t("\"Timbre\" field"), text: [t("Horizontal: dark → bright (tilt filter); vertical: smooth → rough (flutter, saturation, grain).")] } },
  { sel: "kw-panel[tab=klang] .snd-field[data-field=raum]", topic: { title: t("\"Space\" field"), text: [t("Horizontal: narrow → wide (stereo, the lows stay centered); vertical: near → far (reverb; quieter and duller from a distance).")] } },
  { sel: "kw-panel[tab=klang] .snd-field", topic: { title: t("Sound field"), text: [t("Drag the point or click a starting point. Each field only sets its own controls.")] } },
  { sel: "kw-panel[tab=klang] .snd-play", topic: { title: t("Preview"), text: [t("What plays briefly after you release a control: nothing, a single note or the pattern. Your choice is remembered.")] } },
  { sel: "kw-panel[tab=klang] .snd-wave", topic: { title: t("Over time"), text: [t("Waveform of a test tone. For the synth, you draw the envelope here: volume and brightness as curves over time – drag points; double-click adds or deletes a point.")] } },
  { sel: "kw-panel[tab=klang] .snd-dist", topic: { title: t("Distortion"), text: [
    t("The first stage of the track's sound shaping, before timbre and space. Six kinds: **Tube** (warm and round), **Fuzz** (hard and woolly, optionally an octave up), **Wavefolder** (glassy to metallic), **Bitcrusher** (grainy lo-fi), **Filter sweep** (a resonant filter wandering slowly – pads breathe) and **Octave shimmer** (a halo climbing above chords)."),
    t("A **preset** sounds right away; picking a kind starts at its first preset. **Drive** changes the sound, not the loudness – Klangwelt evens out the level. **Tone** sets the brightness, **Mix** blends the distortion into the dry sound (0 = off), and the fourth control does something of its own for each kind."),
    t("The distortion is saved in the project, each change is one undo step, and it sounds the same in the desktop app and in the browser. With several tracks picked, the others follow."),
  ] } },
  { sel: "kw-panel[tab=klang] .snd-fine", topic: { title: t("Fine-tuning"), text: [t("All of the instrument's controls individually. On the right, the sound's measurements (brightness, decay, fundamental …) – the same ones the agent reads.")] } },
  { sel: "kw-panel[tab=klang] .snd-lib", topic: { title: t("My sounds"), text: [t("Saves the current settings under a name – all controls, the position in the fields and, for the synth, the envelope. Saved sounds are available in every project; a click loads one into the track. ✎ renames, the trash can deletes on the second click.")] } },

  // ------------------------------------------------ Rhythm
  { sel: ".rh-genre", topic: { title: t("Genre"), text: [t("Typical patterns of a style with tempo, recommended swing and a tip. A click shows the genre's patterns.")] } },
  { sel: ".rh-pattern", topic: { title: t("Pattern"), text: [t("Puts the pattern in: as the new content of the selected drum clip, otherwise as a new clip in the target track.")] } },
  { sel: ".rh-step", topic: { title: t("Step"), text: [t("A click sets or clears a hit. The bright columns are beats 1 2 3 4. Klangwelt adds the accents itself (loud backbeat, quiet ghost notes).")] } },
  { sel: ".rh-label", topic: { title: t("Drum"), text: [t("A click plays the drum.")] } },
  { sel: ".rh-swing", topic: { title: t("Swing"), text: [t("Delays every second sixteenth – from straight to heavily swung.")] } },
  { sel: ".rh-target", topic: { title: t("Target"), text: [t("Without a selected drum clip, the first pattern or step starts a clip here: after the last clip of a drum track, or in a new track with the genre's sound.")] } },

  // ------------------------------------------------ Song
  { sel: ".song-tpl", topic: { title: t("Template"), text: [t("Loads a style's structure, tempo, key and chords into the editor. Tracks are only written by \"Generate song\".")] } },
  { sel: ".song-cell", topic: { title: t("Cell"), text: [t("How strongly a role plays in a section: off → sparse → full. Sparse means e.g. an arpeggio in eighths instead of sixteenths.")], keys: [[t("Click"), t("more")], [t("Shift + click"), t("less")]] } },
  { sel: ".song-chords", topic: { title: t("Chords"), text: [t("Chords in sequence – lower case is minor (a = A minor, C = C major; F♯ or F#, B♭ or Bb) – or scale degrees (i, IV, V …). Next to them, the bars per chord.")] } },
  { sel: ".song-write", topic: { title: t("Generate song"), text: [t("Writes one track per role (all drums together in \"Beat\") and one clip per section, sets the tempo and zooms to the whole song. Generating again replaces the most recently generated tracks – one undo step brings them back.")] } },

  // ------------------------------------------------ Library
  { sel: ".lib-name", topic: { title: t("Libraries"), text: [t("Name of the active library. A click opens the manager: switch, create a new one (e.g. for experimenting), rename, delete (only the index, never scores).")] } },
  { sel: "[data-help=lib-herunterladen]", topic: { title: t("Download"), text: [t("Opens the catalog of music libraries: PDMX (over 250,000 scores), OpenScore, KernScores with Bach, Mozart and Beethoven, and DCML with harmonic analysis. Each package lists its size and license; a click downloads it and adds it to the active library – in the background, even across a restart."), t("If a download is already running, the button says \"Queue\": the package goes into the queue and starts by itself afterwards – so you can order several packages at once.")] } },
  { sel: "[data-help=lib-warteschlange]", topic: { title: t("Queue"), text: [t("Ordered packages that are downloaded and added after the current job – one after another, each into the library that was active when it was ordered."), t("The × removes a package; \"Remove all\" clears the list. \"Cancel\" only stops the current job; then the next one starts. The queue is lost when you close the app.")] } },
  { sel: "canvas.lib-ruler", topic: { title: t("Score timeline"), text: [t("Drag to move through time, a click sets the cursor, Shift/Ctrl+drag marks a section to listen to or import.")] } },
  { sel: "canvas.lib-roll", topic: { title: t("Score notes"), text: [t("All voices of the selected score.")], keys: [[t("Mouse wheel"), t("scroll")], [t("Ctrl + mouse wheel"), t("zoom")], [t("middle mouse button"), t("drag")]] } },

  // ------------------------------------------------ Harmony
  { sel: "kw-panel[tab=harmonie] .hc-accompany", topic: { title: t("Generate harmony"), text: [t("Chords that carry the melody: one per chord length (\"Duration\" at the top), in the chosen style, closing with a cadence – into the chord track, in the chosen sound, one undo step. Then the progression below edits them.")] } },
  // ------------------------------------------------ Harmony Studio (studio.ts)
  {
    sel: "kw-studio .st-melody",
    topic: {
      title: t("Melody"),
      text: [
        t("The melody right here: a click on a note plays and picks it, dragging moves it – up or down to another pitch – and its right edge makes it longer or shorter. A double-click on an empty spot adds a note, as long as the one you set last; past the clip's end the clip grows by whole bars."),
        t("Delete removes the picked note, ↑ / ↓ move it by a semitone, with Shift by an octave. Each change is one undo step and shows in the timeline too."),
      ],
      keys: [[t("Click on a note"), t("hear it and pick it")], [t("Double-click"), t("Add note")], [t("Del"), t("Remove the picked note")], ["↑ / ↓", t("move selected notes by a semitone (Shift: octave)")], [t("Shift while dragging"), t("off grid")]],
    },
  },
  {
    sel: "kw-studio .st-chords",
    topic: {
      title: t("Harmony line"),
      text: [
        t("Hover over the line: chords that fit the melody there and follow the chord before are suggested – the green bar shows how well a chord carries the melody. A click on an empty spot opens the whole circle of fifths. Rest the mouse on a suggestion or a field of the circle and the chord plays – you hear it before you pick it."),
        t("The **first click** picks the chord, the **second click** further right sets where it ends – on the **Grid** chosen at the top (bars down to sixteenths or triplets), with Shift free. Chords can be as long as you like: the field next to the grid takes the picked chord's length in beats, e.g. 1.5 or 2/3."),
        t("Drag a chord to move it, its right edge to make it longer or shorter – whatever lay there gives way, nothing else moves. A double-click picks another chord for its place, Delete removes it, a click plays it."),
      ],
      keys: [[t("Click, click"), t("Chord, then where it ends")], [t("Shift"), t("off grid")], [t("Double-click"), t("Another chord here")], [t("Del"), t("Remove the chord")]],
    },
  },
  {
    sel: "kw-studio .st-layer, kw-studio .st-layer-add, kw-studio .st-layer-ed",
    topic: {
      title: t("Instruments for the harmony"),
      text: [
        t("Several instruments play the chords together, each its part of them: the whole chord, the **bass**, the **top voice**, the **inner voices** or an **arpeggio** – an octave higher or lower if you like. **+ Bass**, **+ Strings**, **+ Harp arpeggio** … add one with a click."),
        t("Their notes follow the chords: change a chord – here, in the timeline or in the Harmony window – and every instrument plays the new one, in the same undo step. Each instrument is a track of its own, so the mixer and the Sound window work for it too."),
        t("A click on an instrument's name opens its settings: sound, volume, part, octave and a **coloratura** for its voices – a grace note, mordent, turn, trill or a run into the next chord."),
      ],
      keys: [[t("Click on the name"), t("Sound, part, octave, coloratura, mute")]],
    },
  },
  {
    sel: "[data-help=studio], kw-studio",
    topic: {
      title: t("Harmony Studio"),
      text: [
        t("A view of the whole window for melody and harmony only: on top the melody, right below it the chords as blocks as long as they sound, below them the instruments that play the chords. **Other tracks** shows the rest when you need it; **All tracks** goes back."),
        t("Melody notes are green where the chord under them carries them and orange where they rub against it – a tension that wants to resolve."),
        t("**Generate harmony** writes chords for the whole melody, in the style, chord length and sound chosen at the top – one undo step."),
        t("**Melody + harmony** plays only the melody, the chords and their instruments, from the cursor – click again to stop. The **speaker** next to a name silences that line in the studio only, so you hear the others alone; the project, its mute and the export stay as they are."),
      ],
      keys: [[t("Space"), t("Play / stop")], [t("Esc"), t("Cancel")]],
    },
  },
  { sel: "kw-panel[tab=harmonie] .hc-sound", topic: { title: t("Sound"), text: [t("The sound of the chord track for the generated harmony – pad, strings, choir, ocean, mist, organ or plucked. \"Sound of the track\" keeps the one it has; the \"Sound\" window shapes it further."), t("**Halo pad**, **Breathing strings** and **Fuzz wall** bring a distortion along – the \"Sound\" window shows it under **Distortion** and changes it further.")] } },
  { sel: "kw-panel[tab=harmonie] .hc-follow", topic: { title: t("Follow"), text: [t("During playback and when you set the cursor, the progression picks up the chords at that point – your own new chords stay after them.")] } },
  { sel: "kw-panel[tab=harmonie] .hc-chip", topic: { title: t("Progression"), text: [t("The chord clip as a strip – every chord as wide as it is long. A click picks one: it sounds, is selected in the track and the next chord goes after it. Drag it to move it in the order, drag its right edge to change its length – the chords after it follow. What you move in the timeline shows up here.")], keys: [[t("Delete"), t("remove the picked chord – the ones after it close up")]] } },
  { sel: "kw-panel[tab=harmonie] .hc-pick", topic: { title: t("Continuation"), text: [t("A suggestion with scale degree, function and reasoning. Click plays the transition, double-click (or \"+\") puts it into the track after the current chord. The dot in front shows the mood.")] } },
  { sel: "kw-panel[tab=harmonie] .hc-legend", topic: { title: t("Moods"), text: [t("resolving (green), tense (orange), surprising (pink), bright and dark – hover over a mood to highlight only its transitions.")] } },
  { sel: "kw-panel[tab=harmonie] .hc-circle", topic: { title: t("Circle of fifths"), text: [t("Major outside, minor in the middle, diminished inside; the key's chords are colored. The best continuations show a rank and an arrow.")], keys: [[t("Click"), t("preview transition")], [t("Double-click"), t("into the track")]] } },

  // ------------------------------------------------ Context menu
  {
    sel: "[data-help=tasten]",
    topic: {
      title: t("Keys of a drum track"),
      text: [
        t("**Drum kit**: each drum key plays its drum (C2 kick drum, D2 snare, F♯2 hi-hat …). ↑ / ↓ tune the selected hits – a kick drum stays a kick drum, just higher or lower; the hit shows its tuning (+3). To play another drum, drag the hit to its key."),
        t("**Pitch**: every key plays a tuned drum at its pitch (kick drum below C3, tom up to B4, snare from C5) – for melodies and bass lines on drums; ↑ / ↓ transpose."),
        t("The same switch is in the Sound window and in the menu of selected hits (right-click)."),
      ],
      keys: [["↑ / ↓", t("tune (drum kit) or transpose (pitch)")], [t("Shift+↑ / ↓"), t("an octave")]],
    },
  },
  {
    sel: "[data-help=notenlaenge]",
    topic: {
      title: t("Length of new notes"),
      text: [
        t("How long new notes become: Auto, a whole note (1/1) down to a 32nd (1/32), dotted (·, one and a half times as long) or as a triplet (3, two thirds). It applies to the piano, the letter keys of keyboard entry, a double-click or double tap in the piano roll and Alt+click (dragging still sets the length)."),
        t("**Auto**: typed notes are one grid step long (the grid follows the zoom), drawn notes as long as the last one you drew."),
        t("On a phone the button opens the choice. Notes already placed: select them and use **Length** in their menu (right-click or hold)."),
      ],
      keys: [["1 … 6", t("whole … 32nd (keyboard entry)")], [".", t("dotted")], [",", t("triplet")], ["0", t("Auto")]],
    },
  },
  { sel: ".ctx-menu [data-act^=laenge]", topic: { title: t("Note length"), text: [t("Gives the selected notes a new length, their starts stay: **Length** sets 1/1 … 1/16 for all of them, **Longer / shorter** halves, dots (1½×) or doubles each one. A note reaching past the clip's end makes the clip grow by whole bars.")] } },
  { sel: ".ctx-menu [data-act^=raster]", topic: { title: t("Quantize"), text: [t("Moves the selected notes onto the grid: 1/4, 1/8, 1/16 or the view's grid (finer the further you zoom in). The grid follows the song's bars, even if the clip starts offset."), t("\"Quantize\" only moves the starts, \"Start and length\" also the ends – every note stays at least one grid step long.")] } },
  { sel: ".analysis-mode", topic: { title: t("Analysis"), text: [t("One line: a melody with its dynamics, accents and articulation. Several voices: every voice of a choir, a piano or guitar with bass – Auto finds how many there are. The choice applies to the live view, the analysis and converting into notes.")] } },
  { sel: ".ctx-menu", topic: { title: t("Context menu"), text: [t("What you can do with the clicked item: quantize and transpose notes, convert a recording into a melody or rhythm track, delete the selected time range from all tracks. Esc or a click outside closes it.")] } },

  // ------------------------------------------------ Room
  { sel: "kw-panel[tab=raum] .room-switch", topic: { title: t("Room sound"), text: [t("On: the places in the room decide pan, level, reverb and the delay between the ears – the tracks' own pan rests. The first time, every track takes a seat like in an orchestra: recordings and plucked strings in front, winds and synths behind them, brass, bass and organ further back, drums at the very back."), t("Off: everything sounds as before; the places stay saved.")] } },
  { sel: "kw-panel[tab=raum] .room-cams", topic: { title: t("View"), text: [t("Hall: over the conductor's shoulder. Podium: from the listener's head – the score on the desk in front, it turns along with the head. From above: like a seating plan. Dragging the empty room turns the view, the right button shifts it, the wheel zooms.")] } },
  { sel: "kw-panel[tab=raum] .room-seat", topic: { title: t("Seat anew"), text: [t("Seats all tracks again like an orchestra, each in its row by instrument, from left to right in the order of the track list. One undo step.")] } },
  { sel: "kw-panel[tab=raum] .room-edit", topic: { title: t("Edit"), text: [t("Opens the selected track for editing: the \"Sound\" window for instruments, the \"Clip\" window for recordings.")] } },
  { sel: "kw-panel[tab=raum] .room-tray", topic: { title: t("Not in the room"), text: [t("Tracks without a place sound with their own pan. Drag one into the room, click it for a free seat in its row, or seat them all. A player dragged onto this bar leaves the room.")] } },
  { sel: "kw-panel[tab=raum] .room-stage", topic: panelTopics.raum },

  // ------------------------------------------------ Agent
  { sel: ".chat-input", topic: { title: t("Task"), text: [t("Write what the agent should do – e.g. \"Make the kick deeper\" or \"Write a bassline for the selected bars\". Audible tracks and the selected time range are sent along automatically.")], keys: [[t("Enter"), t("send")], [t("Shift + Enter"), t("new line")]] } },

  // ------------------------------------------------ Windows in general
  { sel: ".dk-tab", topic: { title: t("Window tab"), text: [t("Dragging moves the window: onto another window's target cross to dock, onto a tab bar to group, anywhere else to float. The × or the middle mouse button closes it; \"Windows ▾\" brings it back.")], keys: [[t("Esc while dragging"), t("cancel")]] } },
  { sel: "kw-panel[tab=clip]", topic: panelTopics.clip },
  { sel: "kw-panel[tab=analyse]", topic: panelTopics.analyse },
  { sel: "kw-panel[tab=klang]", topic: panelTopics.klang },
  { sel: "kw-panel[tab=rhythmus]", topic: panelTopics.rhythmus },
  { sel: "kw-panel[tab=song]", topic: panelTopics.song },
  { sel: "kw-panel[tab=historie]", topic: panelTopics.historie },
  { sel: "kw-panel[tab=bibliothek]", topic: panelTopics.bibliothek },
  { sel: "kw-panel[tab=fuge]", topic: panelTopics.fuge },
  { sel: "kw-panel[tab=raum]", topic: panelTopics.raum },
  { sel: "kw-panel[tab=harmonie]", topic: panelTopics.harmonie },
  { sel: "kw-panel[tab=agent]", topic: panelTopics.agent },
  { sel: "main.workspace", topic: panelTopics.spuren },
  { sel: "kw-help", topic: panelTopics.hilfe },
];

export interface HelpView {
  topic: HelpTopic;
  /** Tooltip of a deeper element without an entry of its own ("Here: …"). */
  tip: string | null;
  /** Element the help applies to (for recognizing it when freezing). */
  el: Element;
}

function tooltipOf(el: Element): string {
  return (el.getAttribute("title") || el.getAttribute("aria-label") || "").trim();
}

/** Help for an element (with mouse position for areas like the timeline). */
export function helpFor(target: Element | null, x = 0, y = 0): HelpView | null {
  let tip: string | null = null;
  for (let el: Element | null = target; el; el = el.parentElement) {
    const entry = ENTRIES.find((e) => el!.matches(e.sel));
    if (entry) {
      const topic = typeof entry.topic === "function" ? entry.topic(el, x, y) : entry.topic;
      const own = tooltipOf(el);
      // tooltip of a deeper element or dynamic tooltip of the element itself
      const extra = tip ?? (own && !topic.text.some((p) => p.includes(own)) ? own : null);
      return { topic, tip: extra && extra !== topic.title ? extra : null, el };
    }
    if (!tip) {
      const own = tooltipOf(el);
      if (own) tip = own;
    }
  }
  return null;
}

export const HELP_COUNT = ENTRIES.length;

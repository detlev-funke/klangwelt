# Changelog and releases – the procedure

How a change gets from a commit to the **What's new** window, CHANGELOG.md and a
GitHub release – for the browser version (this repository) and the desktop app
([klangwelt-desktop](https://github.com/detlev-funke/klangwelt-desktop)). The format
of a single entry is described in detail in [changelog/README.md](../changelog/README.md).

```mermaid
flowchart LR
  A["Change + entry<br>changelog/unreleased/&lt;id&gt;.json"] --> B["Release (local)<br>npm run changelog -- release"]
  B --> C["Desktop tag (local)<br>npm run release:tag"]
  C --> D["Check<br>release build, tests, notes"]
  D --> E["Push with tags<br>(by hand)"]
  E --> F["GitHub release<br>browser notes"]
  E --> G["Desktop release<br>Klangwelt-&lt;version&gt;.exe"]
  E --> H["GitHub Pages<br>browser version"]
```

Everything up to the push happens locally and can be undone. Pushing is always done
by hand – agent sessions never push.

## 1. Every change brings its entry

A change a user can notice gets **one JSON file** in `changelog/unreleased/`, committed
in the same commit as the change. One file per change keeps parallel sessions out of
each other's way: nobody edits a shared list.

```json
{
  "type": "added",
  "title": { "en": "Track groups", "de": "Spurgruppen", "fr": "…", "it": "…", "es": "…", "nl": "…", "pl": "…" },
  "text":  { "en": "pick tracks with Ctrl+click …", "de": "Spuren mit Strg+Klick …", "fr": "…", "it": "…", "es": "…", "nl": "…", "pl": "…" },
  "image": "track-groups.webp",
  "dev": "Project.groups and Track.group in the core …"
}
```

| Field | Content |
|---|---|
| file name | the entry's id: lowercase, digits, hyphens, named after the topic (`track-groups.json`) |
| `type` | `added`, `changed`, `fixed`, `removed` – or `internal` (only in CHANGELOG.md, English only) |
| `platform` | optional: `browser` or `desktop` if only one is affected |
| `title` | short bold name per language, at most 80 characters, no colon (the layout adds it) |
| `text` | one line per language (`en de fr it es nl pl`) that continues after the colon – for users, in the UI's own words |
| `image` | optional screenshot of a bigger feature (see below) |
| `dev` | optional technical line in English, only in CHANGELOG.md |

Rules of thumb:

* **One entry per change as a whole.** A follow-up fix to a feature that isn't released
  yet edits that feature's entry instead of adding a second one.
* **Write for the people using Klangwelt:** what they can do now or what works
  differently. Menu and window names as in `ui/src/i18n/*.ts`, the UI's form of address
  (German "du", French "vous"). File and function names belong in `dev`.
* **Screenshots are generated, not drawn**, from the English UI only: add a shot named
  after the entry's id to `tests/web/changelog-shots.mjs`, build the browser version
  (`npm run build:web` in `ui/`) and run
  `node tests/web/changelog-shots.mjs <id>` – it writes `changelog/images/<id>.webp`.
  Commit the picture together with the entry.
* **Check** in `ui/`: `npm run changelog -- check` (the unit tests, `npm run test:unit`,
  check the same: every language there, known types, CHANGELOG.md up to date).

Until the next release the entries already show in the app, at the top of What's new
under "Since version …".

## 2. Making the release (klangwelt)

When the entries for a release are committed and the tests are green, in `ui/`:

```bash
npm run changelog -- release
```

An agent session adds its attribution:
`npm run changelog -- release "--trailer=Co-Authored-By: …"`.

The command

1. names the version after the current date and time: `2026.11.22+1316` is
   22 November 2026, 13:16 (valid SemVer – several releases a day are fine),
2. moves the **committed** entries from `changelog/unreleased/` into
   `changelog/releases/2026-11-22-1316.json`,
3. rewrites CHANGELOG.md and sets the version in `ui/package.json` (and the lock file),
4. commits exactly these files as `Release 2026.11.22+1316` and tags the commit
   `v2026.11.22+1316` – locally.

Entries other sessions haven't committed yet stay for the next release; other staged
changes stay staged. The command refuses while one of the files it writes has
uncommitted changes, and it refuses entries whose screenshot isn't committed (the
GitHub notes link the picture in the tagged commit).

## 3. The desktop app follows (klangwelt-desktop)

```bash
npm run release:tag
```

It moves the `klangwelt/` submodule to the release commit (if it isn't there yet),
commits the new pointer as `Release <version>` and sets the **same tag** in
klangwelt-desktop. The browser version and the desktop app share one version number;
the desktop app reads it from `klangwelt/ui/package.json`.

## 4. Checking before the push

* The desktop app builds from the tagged state: `npm run release` in klangwelt-desktop.
* What's new shows the release: `KLANGWELT_EXE=target/release/klangwelt.exe
  KLANGWELT_STUMM=1 node --test tests/e2e/changelog.test.mjs` (desktop) and
  `tests/web/changelog.test.mjs` (browser, after `npm run build:web`).
* The GitHub notes look right: `npm run changelog -- notes 2026.11.22+1316` in `ui/`
  (`--platform=desktop` for the desktop app's notes).
* Both tags exist: `git tag --points-at HEAD` in each repository.

## 5. Publishing: push with the tags

By hand, klangwelt first, then klangwelt-desktop:

```bash
git push --follow-tags
```

Then GitHub does the rest:

| Repository | Workflow | Trigger | Result |
|---|---|---|---|
| klangwelt | `.github/workflows/pages.yml` | push to `main` | the browser version on [GitHub Pages](https://detlev-funke.github.io/klangwelt/) |
| klangwelt | `.github/workflows/release.yml` | tag `v*` | GitHub release "Klangwelt &lt;version&gt;" with the notes from the release file |
| klangwelt-desktop | `.github/workflows/release.yml` | tag `v*` | builds `klangwelt.exe` on Windows (about 6 minutes) and attaches `Klangwelt-<version>.exe` to its release |

A push without the tags publishes the browser version but no release: push the tags
afterwards (`git push --tags`), and the two release workflows run then.

## 6. In the app

`npm run build` writes `ui/dist/changelog/<lang>.js` (one module per language, without
internal entries) and copies the screenshots; `ui/src/components/whatsnew.ts` shows
them in the gear menu → **What's new**, each picture loaded only when it scrolls into
view. The desktop app carries them in the exe; the browser version's service worker
keeps each picture once it was shown. After an update – a release newer than the one
remembered in `localStorage` (`klangwelt.changelog.seen`) – a note and a dot on the gear
point to the window until it was opened. A first start shows nothing.

## Corrections afterwards

Texts can be fixed at any time: after a release in `changelog/releases/*.json`, then
`npm run changelog -- markdown` rewrites CHANGELOG.md. An already published GitHub
release keeps its notes until they are edited there; the app shows the corrected text
with the next deployment.

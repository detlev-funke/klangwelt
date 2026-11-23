# Changelog and releases – the procedure

How a change gets from a commit to an in-app **What's new** window, a CHANGELOG.md and
a release on the code host – for an app in one repository, optionally with a second
repository (a "shell", e.g. a desktop wrapper) that includes the first one as a
submodule and is released alongside it.

```mermaid
flowchart LR
  A["Change + entry<br>changelog/unreleased/&lt;id&gt;.json"] --> B["Release (local)<br>release command"]
  B --> C["Shell tag (local)<br>tag command"]
  C --> D["Check<br>build, tests, notes"]
  D --> E["Push with tags<br>(by hand)"]
  E --> F["Release<br>with notes"]
  E --> G["Shell release<br>with build artifact"]
  E --> H["Deployment<br>of the main branch"]
```

Everything up to the push happens locally and can be undone. Pushing is always done
by hand – automated or agent sessions never push.

## 1. Every change brings its entry

A change a user can notice gets **one JSON file** in `changelog/unreleased/`, committed
in the same commit as the change. One file per change keeps parallel work out of each
other's way: nobody edits a shared list, nobody merges or splits hunks in it.

```json
{
  "type": "added",
  "title": { "en": "Dark mode", "de": "Dunkles Design" },
  "text":  { "en": "switch it on in the settings; it follows the system by default.", "de": "in den Einstellungen einschalten; standardmäßig folgt es dem System." },
  "image": "dark-mode.webp",
  "dev": "Colors as CSS variables, one set per theme."
}
```

| Field | Content |
|---|---|
| file name | the entry's id: lowercase, digits, hyphens, named after the topic (`dark-mode.json`) |
| `type` | `added`, `changed`, `fixed`, `removed` – or `internal` (developers only: shown in CHANGELOG.md, not in the app; one language is enough) |
| `platform` | optional, when the app runs on several platforms and only one is affected |
| `title` | a short name per UI language, shown in bold; a length limit (e.g. 80 characters), no colon – the layout adds it |
| `text` | one line per UI language that continues after the title's colon – for users, in the UI's own words |
| `image` | optional screenshot of a bigger feature (see below) |
| `dev` | optional technical line, only in CHANGELOG.md |

Rules of thumb:

* **One entry per change as a whole.** A follow-up fix to a feature that isn't released
  yet edits that feature's entry instead of adding a second one.
* **Write for the people using the app:** what they can do now or what works
  differently. Use the names of menus and windows exactly as the UI shows them, and the
  UI's form of address. File and function names belong in `dev`.
* **Every UI language, every time.** The check refuses an entry with a language missing,
  so the translation is written with the change, not later.
* **Screenshots are generated, not drawn**, from one UI language only (the app shows the
  same picture in every language): a script drives the built app in a headless browser,
  one scene per entry id, and writes `changelog/images/<id>.webp`. Commit the picture
  together with the entry.
* **Check** before committing: a check command validates every entry (languages,
  types, lengths, pictures present); the unit tests run the same check and fail if
  CHANGELOG.md is out of date.

Until the next release the entries already show in the app, at the top of What's new
under "Since version …".

## 2. Making the release

When the entries for a release are committed and the tests are green, the **release
command** (a small script in the repository, run locally):

1. names the version after the current date and time: `2026.11.22+1316` is
   22 November 2026, 13:16 – valid SemVer (the date as major.minor.patch, the time as
   build metadata), so package managers accept it and several releases a day are fine,
2. moves the **committed** entries from `changelog/unreleased/` into
   `changelog/releases/<date>-<time>.json`,
3. rewrites CHANGELOG.md and sets the version in the package manifest (and its lock
   file),
4. commits exactly these files as `Release <version>` and tags the commit
   `v<version>` – locally.

Entries that aren't committed yet stay for the next release; other staged changes stay
staged. The command refuses while one of the files it writes has uncommitted changes,
and it refuses entries whose screenshot isn't committed (the release notes link the
picture in the tagged commit). An agent session can add its attribution as a commit
trailer.

## 3. The shell follows (optional second repository)

A **tag command** in the shell repository moves the submodule to the release commit (if
it isn't there yet), commits the new pointer as `Release <version>` and sets the **same
tag** there. Both share one version number: the shell reads it from the main
repository's manifest.

## 4. Checking before the push

* The shell builds from the tagged state (its release build).
* What's new shows the release: the end-to-end tests for that window, in the app and in
  the shell.
* The release notes look right: a notes command prints them for a version (per platform
  if needed).
* Both tags exist: `git tag --points-at HEAD` in each repository.

## 5. Publishing: push with the tags

By hand, the main repository first, then the shell:

```bash
git push --follow-tags
```

Then CI does the rest:

| Repository | Trigger | Result |
|---|---|---|
| main | push to the main branch | the app is deployed (e.g. a static site) |
| main | tag `v*` | a release "<name> <version>" with the notes from the release file |
| shell | tag `v*` | the shell is built (e.g. a Windows executable) and attached to its release |

A push without the tags deploys the app but makes no release: push the tags afterwards
(`git push --tags`), and the release workflows run then.

## 6. In the app

The build turns the release files into one data module per UI language (without
`internal` entries) and copies the screenshots next to it; the What's new window shows
them, each picture loaded only when it scrolls into view. After an update – a release
newer than the one the app remembered locally – a note and a marker on the settings
button point to the window until it was opened. A first start shows nothing.

## Corrections afterwards

Texts can be fixed at any time: after a release in `changelog/releases/*.json`, then a
markdown command rewrites CHANGELOG.md. An already published release keeps its notes
until they are edited there; the app shows the corrected text with the next deployment.

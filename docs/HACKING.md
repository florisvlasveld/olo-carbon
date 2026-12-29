# Building and testing

[DESIGN.md](DESIGN.md) says how the app works inside, [UX.md](UX.md) what each
window does, [MEASURED.md](MEASURED.md) what was measured.

## Where things are

- `core/`: the crate `carbon-core`. Recording, cutting, the providers, joining,
  files, costs, the service, and the stand-ins for tests. It draws nothing.
- `engine/`: `carbon-engine`, which runs the local models. A process of its own
  for each job.
- `app/`: `carbon`. The windows, the service's notifications and its sign in the
  Deskbar, the command line. Its words in twelve languages are in `app/words`.
- `data/`: the desktop entry and the icon, which `tools/icon` draws.
- `research/`: the scripts that measured the models.
- `work/`: ignored by Git. The Olo checkout, the models for tests, pictures of
  tests that failed.

## Building

`tools/build v2026.12.23` checks Olo out at that tag in `work/olo-v2026.12.23`,
copies the three crates and `olo-app-update` into it and builds them with Olo's
toolchain. It patches nothing in Olo. `--test` and `--clippy` run the tests and clippy.

- After a change always go through `tools/build`: a bare `cargo` in the checkout
  builds the copy that is there.
- Such a `cargo` command needs the same settings, or everything is built again:
  `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`.
- A debug build never meets a real provider. It takes addresses on this computer
  from `CARBON_CLOUD` (all providers), `CARBON_GOOGLE_LOGIN` and `CARBON_MODELS`,
  keeps keys in the folder `CARBON_KEYS` instead of the login keyring, and refuses
  without them.
- `CARBON_DATEBOOK` is a program to ask for the day's events instead of Datebook.
  `tools/desk start NAME --meetings` makes one with invented meetings.

- `olo-app-update`, which finds and installs new versions, is built at the commit that
  `tools/build` names. Four other apps use it too. To change it, work in its own
  repository and then name the new commit.
- With `CARBON_UPDATES_FROM` nothing asks the real GitHub. `tools/desk` always sets it.
  In a test the file `share/carbon/TRIAL-RELEASE` beside the program says which release
  it is, and `target/debug/examples/github FOLDER` serves releases from a folder.

## What agents read

Olo's agents and its keyboard hints read a window as a tree (`tools/desk tree NAME`),
which the kit's own controls fill. What Carbon draws itself says what it is with
`agent`, `agent_value` and `agent_selected`: the bars in Costs, the dots in Models, the
levels, and the names and lines of a transcript. Without that it isn't in the tree. A
figure that only a tip has isn't there either. Buttons with the same words, such as
Download, have the model as their value.

## Words

Each word a person reads is an English literal in `w("…")`, `say!("…")` or
`count(n, "…", "…")`, or in a list whose items go through `w`. To add one, write its
translation in each of the twelve files in `app/words`. `app/src/words.rs` has the format. The
app's tests name every word that a language lacks, and every translation that lost a `{}`.
They also find a capitalised word in a list, the reasons in `say::REASONS` and what
`core/src/models.json` says about a model. `every-menu-is-in-every-language` looks up what
the menus show.

The name Carbon is never translated or left out: a test compares every sentence.

`cli.rs`, the log, and what is saved or copied stay in English. What Carbon itself calls a
recording or a speaker ("Meeting", "Me", "Speaker 1") is kept in English, and a window shows it
with `say::title` and `say::person`.

Our own files come first, and Olo's own words after them. A word that Olo's catalog has with
another meaning needs a line of its own, and a place in `OUR_MEANING` in the tests: Olo's
"Stop Recording" is about the screen. When one English word means two things of ours, write
what it is about behind it: `Call [level]`. Nobody sees the part in brackets.

`CARBON_WORDS=marks` in a debug build puts ⟦⟧ around every word that comes from a catalog.
What a window then shows without them, and isn't a name or what somebody said, can't be
translated.

Look at a new window in German, Russian and Japanese before it is done, and run
`tools/ui-lint --language de`. German and Russian have the longest words. A column or a label
that holds a word takes its width from it (`say::wide`).

## Another provider

1. A file like `core/src/deepgram.rs`: what it is asked, and how its answer is read.
   Take both from the provider's own documentation.
2. A `Provider` in `core/src/cloud.rs`. The compiler then asks for the rest, such as
   what it does with the sound (`training`). Carbon switches training off itself where
   it can.
3. Its words in `app/src/say.rs`, its model in `research/bench/catalogue.py` and
   `core/src/models.json`, and its terms with their address in MEASURED.md.
4. Its answers in `core/src/standin.rs`, and the provider in `KEYED` in
   `core/tests/job.rs`: it then gets the same tests as the others.

## A release

```
CARBON_RELEASE=v2026.12.23-1 tools/build v2026.12.23 --release
T=work/olo-v2026.12.23
tools/package $T/target/release $T v2026.12.23-1 aarch64 work/release
tools/release-test work/release/carbon-2026.12.23-1-aarch64.tar.zst
```

- `CARBON_RELEASE` is the release that About and `--version` name.
- A release's `carbon-engine` is compiled for x86-64 with AVX2 and FMA, or for ARM
  with dotprod and fp16. On an older processor it says so. On an M1 Pro this is as
  fast as compiled for that very processor. `TRANSCRIBE_CMAKE_ARGS` changes it.
- GitHub makes the public releases: `.github/workflows/build.yml`. Its two images
  are in `ci/`, and it runs every window test before it publishes anything.
- Its page begins with the top part of `NEWS.md`. Write there what changed before you
  publish.
- `install.sh` puts the new files beside the old ones and renames them, the program
  last. The service sees that and starts itself again as the new one, but not while it
  records or transcribes. `tools/app-test an-update-waits-for-the-recording`
  tries it. Install in the window does the same without `install.sh`.

## Tests

| What | How |
| --- | --- |
| The library and the service, against stand-ins | `tools/build TAG --test` |
| Recording and playing, on a sound server without hardware | `tools/sound-test TAG` |
| The whole program on test desktops | `tools/app-test`, or `tools/app-test NAME` for one |
| A call in the real Google Chrome, when Chrome or `core/src/calls.rs` changes | `tools/chrome-call` |
| A finished release, with real downloads of 670 MB | `tools/release-test ARCHIVE` |
| The layout of the windows | `tools/ui-lint --review --screen 2560x1600 --scales 1,1.25,1.5,1.75,2` |
| The tiled layouts | `tools/ui-lint --tiles --screen 2560x1600 --scales 2` |
| The layout in the longest languages | `tools/ui-lint --language de`, and `ru` and `ja` |

The last four need some of Olo's own programs and the examples, built in
the same checkout: `cargo build -p app_server -p olo-bus -p olo-session
-p olo-notifications -p olo-deskbar -p olo-fakesound -p olo-chrome` and `cargo build
-p carbon-core -p olo-app-update --examples`.

Some window tests transcribe or learn a voice. They look in `work/models` for the
voice detector, the diarizer, the model that knows voices and Cohere Transcribe 2
Nano (670 MB together), under the file names in `core/src/models.json`, which also
has the addresses. Without them those tests
are skipped and the last line says so.

A finished release can go through the window tests on another Olo than it was built
for, such as one with changes of its own, without a build. Make a folder with that
Olo's `tools`, `data` and `LICENSE`. In its `target/release` go copies of
`olo-app-server`, `olo-bus`, `olo-session`, `olo-notifications` and `olo-deskbar`, what
the archive has in `bin`, its `LICENSE-TRANSCRIBE-CPP`, and `examples` with `standin`,
`invent`, `speech` and `github` from a checkout of `tools/build`. Then run
`tools/app-test` with `OLO_TREE` naming the folder and `TSESSION_PROFILE=release`.

Don't run the window tests with `nice`. The engine lowers its own priority already, and
lower still on a busy computer it doesn't finish before a test's deadline.

The engine's test of voices compares with the reference values in
`engine/src/voice.txt` when `CARBON_VOICE_MODEL` is the path of that model.

`tools/ui-lint` leaves out "not in the keyboard profile": Olo's profiles know
only Olo's own apps.

## A test desktop to look at

```
tools/desk start a --google      a hidden desktop with six invented meetings
tools/desk app a                 opens Carbon there
tools/desk do a costs            chooses a menu command
tools/desk talk a FILE.wav mic   someone speaks
tools/desk shot a OUT.png
tools/desk stop a
```

`tools/desk --help` has the options. Each desktop has a home, a bus, a runtime
folder and a sound server of its own. Two that shared a runtime folder also
shared Carbon's service, and a recording landed on the wrong one.

`tools/pictures` makes the pictures of the documentation.

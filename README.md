# Carbon

<img src="data/io.github.florisvlasveld.Carbon.svg" width="96" height="96" alt="Carbon’s icon: a voice in a speech bubble, and before it the same in words">

![A transcript in Carbon](docs/pictures/transcript.png)

Carbon records meetings on [Olo Desktop](https://olo-desktop.com), the Linux
desktop in the spirit of BeOS, and writes down who said what. It works for
calls in the browser and for people in one room. You choose what writes the
transcript: a model on your own computer, or one in the cloud.

Carbon isn't part of Olo, and Olo's authors don't make it.

| | |
| --- | --- |
| ![While recording](docs/pictures/recording.png) | ![Choosing a model](docs/pictures/models.png) |
| While recording | Choosing a model |
| ![What the cloud cost](docs/pictures/costs.png) | ![Two transcripts of one meeting, in dark](docs/pictures/two-dark.png) |
| What the cloud cost | Two transcripts of one meeting, here in dark |

## Status

Carbon is young. It records, transcribes with three local models and with five
cloud providers, and puts the transcript in a folder. It has been tested with
public recordings, hardly with real meetings. Of the cloud providers only Google was
tried for real. The others were built from their documentation, so please
[say so](https://github.com/florisvlasveld/olo-carbon/issues) when one doesn't work.

When a call starts, a notification asks whether to record it, and the recording
stops when the call is over. With
[Datebook](https://github.com/florisvlasveld/olo-datebook), a calendar for Olo, it gets
the title and the guests of the meeting, and today's meetings stand above your
recordings.

These parts are planned: names from Google Meet, and text during the meeting.

## Install

Each Carbon release is built for one Olo release. Install the one for the Olo you
run (Preferences ▸ About Olo shows its version).

1. Download `carbon-VERSION-x86_64.tar.zst` from the
   [releases](https://github.com/florisvlasveld/olo-carbon/releases) for your Olo
   version. The `aarch64` archive is for an Olo built from source at that release's
   tag, since Olo's own releases are x86_64 only.
2. Unpack it and run its installer, which puts Carbon in `~/.local`, for your
   account alone:

   ```
   tar --zstd -xf carbon-2026.12.25-3-x86_64.tar.zst
   carbon/install.sh
   ```

3. Open Carbon from Deskbar's Olo menu, under Other Applications.
4. Choose a model in Carbon ▸ Models…. A local one is downloaded there. One in the
   cloud needs an account of your own there: Set Up asks for its key. For Google,
   sign in with `gcloud auth application-default login` in Terminal and fill in your
   project.
5. Record something short, and see whether both levels move.

The local models need a processor with AVX2 and FMA (from about 2013), or an ARM one
from about 2018. They are 0.6 to 2.5 GB to download. A cloud model needs two small
ones too, which find the speech and tell the voices apart on your computer.

`carbon/uninstall.sh` removes the programs and leaves your transcripts, recordings and
models.

### New versions

Once a day Carbon looks whether there is a newer Carbon for the Olo you run, and says so
at the foot of its window. **Install** puts it in place, and the window goes on as the
new version. Nothing is installed without that click. While Carbon records or
transcribes, the new version waits until that is over. Carbon ▸ Check for Updates… looks
at once, and Check for Updates Automatically turns the daily look off.

After an update of Olo itself, Carbon looks for the one that fits it. If Carbon doesn't
open any more, run `carbon --update`, or install the new archive by hand as above. When you
built Olo from source, Carbon asks `git` which release is in the folder you built it in. If
that doesn't tell, because the folder is gone for example, Install first asks you whether
your Olo includes the release.

## Use

- With Datebook, **Today** has the meetings that are still to come. Choose one to see
  who is invited, and to record it under its name. Time that you keep for yourself
  isn't in the list. Was a recording another meeting? **Transcript ▸ Rename…** has the
  meetings around that time.
- **Record a Call** records your microphone and what the computer plays, as two
  tracks. Your own track becomes "Me". **Record in a Room** records the
  microphone alone, and tells the voices apart.
- Carbon ▸ Your Voice… lets Carbon learn your voice, so that you are "Me" in a room
  too. In a test with 14 people in 8 recorded meetings it found them 24 of 25 times, and
  never took somebody else for them. You teach it once: it also knows you in another
  language and at another microphone.
- Record ▸ Microphone chooses another microphone than the one Olo uses.
- Stop, and the transcript is made. You can close the window: a small service
  does the work and tells you when it's ready.
- While Carbon records you can read other transcripts. You can't play them,
  because the sound would end up in the new recording.
- Double-click a line to hear it from there. A click chooses it, and Play and Space then
  begin at that line. Click a speaker's name to say who it is.
- In a meeting with one other person, that person's name stands at what the other voice
  says. You can change it like any other name.
- **Transcribe Again** takes another model. You see both results and choose
  which one to keep.
- Carbon ▸ Models… shows for each model how good it is in your languages, and
  what it costs or how long it takes on your computer.
- Carbon ▸ Costs… shows what the cloud cost, by month and by meeting. You can
  set a limit for a month and save the list as CSV.
- Transcripts go to `~/Documents/Carbon`, as Markdown to read and as JSON with
  the time of every word.
- The sound is deleted 2 days after it was transcribed. Carbon ▸ Keep Sound
  changes that.
- A right click on a line copies it, plays from there, or changes the name of who speaks.
  A right click on a recording in the list has what you can do with it.
- Delete… there, or in the menu Transcript, deletes a recording with its sound and its
  transcript. The files in your folder stay.

Carbon's windows and notifications are in the language Olo is set to, for the thirteen
languages Olo has. The translations were made by a language model. Somebody who speaks Dutch has
read the Dutch, and nobody has read the others yet. Someone who knows a language better is
welcome to improve them: they are in `app/words`. What Carbon writes in your folder and in Terminal stays in English around what
was said, because other programs read it. Which languages it can transcribe depends on the
model.

Carbon doesn't tell the others in a call that you record. That is up to you, and in
many places they have to agree.

## Where your sound goes

With a local model the sound stays on your computer. With one in the cloud it goes
to that provider, under your own account. Silences of more than two seconds
aren't sent.

| Provider | Sound goes to | Trains on it |
| --- | --- | --- |
| Google Cloud | EU | No |
| Azure | The region of your resource | No |
| AssemblyAI | EU | No, not with what goes to its servers in the EU. Carbon uses no others |
| Deepgram | EU | No, Carbon says so with every request |
| ElevenLabs | United States | **Yes, unless you switch it off in your account.** Carbon can't see whether you did, and warns |

Keys are kept in your login keyring. For Google Carbon keeps nothing: you sign in with
its own `gcloud` command. [docs/MEASURED.md](docs/MEASURED.md#who-trains-on-the-sound) has where each
provider says this.

To look for a new version, Carbon asks GitHub for its public list of releases. GitHub
sees your internet address and that Carbon asks, and nothing about you or your
recordings.

If you let Carbon learn your voice, it keeps 256 numbers that describe it, on this
computer. It doesn't keep the sound, and it remembers nobody else's voice.

## In Terminal and in scripts

```
carbon --record "Standup"     records a call
carbon --record --room        records people in one room
carbon --stop                 stops, and transcribes
carbon --list                 lists the recordings
carbon --print ID             prints a transcript
carbon --costs 2026-12        what a month cost, as CSV
carbon --check-update         asks GitHub for a newer Carbon, as JSON
carbon --update               the same, and installs it
```

`carbon --help` has the rest.

## Building

`tools/build v2026.12.25` builds Carbon in a checkout of that Olo release. It
needs CMake and a C++ compiler. [docs/HACKING.md](docs/HACKING.md) has more.

## Credits

- The local models run on [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp).
- Your voice is recognised with
  [ResNet34-LM](https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34-LM) by
  WeSpeaker, trained on VoxCeleb2
  ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), unchanged. Carbon
  downloads it from there.
- `core/src/sample.opus`, which measures how fast a model is on your computer,
  is cut from [FLEURS](https://huggingface.co/datasets/google/fleurs) by Google
  ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)). Sentences were
  joined and converted to Opus.

Carbon is under the [MIT License](LICENSE). The models have licences of their
own.

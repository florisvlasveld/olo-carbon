# How Carbon works

Carbon records a meeting, writes down word for word who said what, and puts the
result in a folder. It makes no summaries and has no notepad. [MEASURED.md](MEASURED.md)
has the measurements behind the choices here, [UX.md](UX.md) the windows.

## From sound to text

```
your microphone ──► track "me"   ─┐                 ┌─ words ── local model or cloud
                                  ├─► cut at pauses ┤
what Chrome plays ─► track "them" ┘                 └─ who ──── local diarizer
                                                          │
                                       joined on time ◄───┘
                                              │
                                   transcript ─► folder
```

1. **Record.** Two Opus files, about 45 MB for 90 minutes, written to disk every
   few seconds. A crash or an empty battery costs seconds. Nothing is
   transcribed until the sound is safe.
2. **Find the speech.** The voice detector marks where someone talks. Silence is
   never sent to a cloud, which saves money.
3. **Write the words.** Local models get pieces of at most 20 seconds, cut at
   pauses. Google gets each track in parts of about 10 minutes, so a failed part
   is cheap to send again.
4. **Decide who.** In a call, the microphone is "Me". The diarizer splits the
   other track when several people share it. In a room, it splits the microphone,
   and your own voice becomes "Me" when it is recognised with certainty. If not,
   nobody is called "Me". See Your own voice.
5. **Check.** Speech that produced no words is sent once more. If it still gives
   nothing, the transcript says so at that point. Text never disappears without a
   mark, which is what the local models did in the test.

## The parts

| Part | What it does |
| --- | --- |
| `carbon` | The window, the Deskbar indicator, the settings and the command line |
| `carbon --service` | Notices calls and records. Small, always the same process, never runs a model |
| `carbon-engine` | Runs the local models in a process of its own. It starts for a job and ends after it, so its 1 to 4 GB of memory are given back, and a fault in it can't touch a recording |
| `carbon-core` | The library under all three: recordings, providers, joining, files, and stand-in servers for the tests |

It is built like Tickbox and Datebook: a repository of its own, compiled inside a
checkout of an Olo release. One thing is new for these apps: transcribe.cpp is
C++, so the build needs CMake and a C++ compiler.

### One interface for every model

Each model, local or cloud, says what it can do and gets the same request:

- **Can do:** languages, word times, a list of names, its longest piece, where the
  sound goes.
- **Gets:** a piece of sound, languages, names.
- **Gives:** words with times.

Speaker labels from a provider are used only when they beat the local ones. For
Google they don't.

There is no silent switch from local to cloud. If the chosen model fails, the
sound stays, and Carbon says what went wrong and offers to try again.

### Signing in to Google

Carbon reads the login that `gcloud auth application-default login` made, asks
for the project and uses the `eu` location. When a company makes that login
expire, Carbon says so and gives the command. Signing in from Carbon itself, with
Olo's own Google sign-in, comes later.

### Keys of the other providers

- A key is kept in the login keyring, after the provider said that it knows it. No
  sound is sent for that. It is never shown, and never in the settings or a log.
- It goes to the provider's own address and to no other: redirects aren't
  followed, and for Azure only the name of a resource can be filled in, never a
  strange address.
- When the keyring is locked, nobody is asked to open it: that may be hours after
  you left. The recording stays, and Carbon says why.

### Training on your sound

Carbon always switches it off where a request can do that, or uses the servers where
it doesn't happen. There is no setting for it. Where Carbon can't do or see it,
which is ElevenLabs, Set Up has a warning, and so has the list while that model is chosen. What each provider
says is in [MEASURED.md](MEASURED.md#who-trains-on-the-sound). A new provider needs an answer in `Provider::training`
before it can be added.

### Never paying twice

Finished parts are kept, so only what failed is sent again. AssemblyAI answers
later instead of at once: Carbon asks every 3 seconds, and when that fails for a
while the next try asks for the same transcript. After 30 minutes it gives up. It
deletes what is there also when you stop it.

### Your own voice

Carbon learns it when you ask for it: you talk for 30 seconds, or it takes your
side of a call, or the speaker in a room of whom you say "that's me". It keeps
256 numbers in `~/.local/share/carbon/voice.json`, which only you can read, and
no sound. "Forget It" deletes them.

- After a meeting in a room the engine makes such numbers for every voice in it,
  and the job compares them with yours. The numbers of the others are gone when
  the transcript is made. They are written nowhere.
- It learns from a call only when one voice has at least 80% of the speech at your
  microphone. Otherwise it might learn a colleague's.
- When the comparison fails, the transcript is made all the same, with a number for
  everybody.
- Its model comes with the first lesson (27 MB). It runs in `carbon-engine`, with
  tract, which Olo uses to recognise faces.

### The microphone

Carbon records the microphone that Olo uses, unless you choose another one in
Record ▸ Microphone. Olo takes the sound of the speakers out of its own microphone
only. So for another one, which isn't on your head, Carbon says that you should
wear headphones. When the chosen microphone isn't connected, or goes away during a
call, the one that Olo uses takes its place and the window says so.

### Quality, cost and time

- **Quality** comes from published error rates for each language, averaged over
  the languages you chose, never a general score. Point at the dots for the figure
  and its source. Where nobody measured a language, it says "not measured".
- **Cost** counts both tracks. A recording shows what it will cost before you
  send it, and what it did cost. Carbon asks before it passes the limit you set
  for a month.
- **Time** is measured on your computer with a short test after the download.

## Calls

- **Start.** A program listens to the microphone for 5 seconds, and it is heard, or
  the calendar has a meeting: "“Weekly Standup” has started. Record it?" The title
  and the guests come from Datebook. A recording started by hand gets them too, unless
  one of today's meetings is chosen in the window: then it gets that one's.
- **Stop.** When the call ends, Carbon counts down 10 seconds with "Keep
  Recording". A recording in a room is only stopped by hand.
- **The next meeting.** When the program listens again during the countdown, that is
  a page that was opened anew, or the next meeting. Carbon can't tell, so it records
  on and asks.
- **Back within 10 minutes.** The call can go on in the same recording, and so in the
  same transcript and file. What was transcribed already isn't sent to a cloud model
  again where the cuts stayed the same, and names that were given stay. When the
  calendar has another meeting now, it isn't offered.
- **Who the other is.** With one other person in the calendar's meeting and one other voice
  in the recording, the voice gets that name. Someone who declined doesn't count, and
  someone whose name nobody knows does, so then there is no name. With more voices, or in
  a room where Carbon doesn't know which voice is yours, everybody keeps a number. A name
  that you gave stays, and choosing another meeting for the recording changes only one
  that Carbon gave.
- Ask to Record Calls, in the menu Carbon, turns the question off.

Carbon asks the sound server who listens and who plays, and is told of each
change, so nothing polls. This is what Chrome does ([`tools/chrome-call`](../tools/chrome-call)
shows it with the real one):

| In the call | Chrome's listening stream | The stream the others are heard through |
| --- | --- | --- |
| You mute in the page | stays | stays |
| The page lets go of the microphone | goes | stays |
| You hang up | goes | goes, within a tenth of a second |

So a call is over when both are gone for 2 seconds. When only the microphone is
gone for 90 seconds, Carbon asks and records on. What Google Meet itself does while
you are muted is still to be seen in a real meeting. Both ways are covered.

Left out are Olo's and Carbon's own streams, Mike's, and every filter between the
programs and the hardware (`node.link-group`). Some laptops have such a filter for the
microphone and one for the speakers. Neither has a name, and together they look like a
program in a call. Another program that always listens is asked about once, and hides no
call in another program.

Carbon doesn't tell the others that you record. That stays up to you, and the
notification says so the first time.

## What it writes

In `~/Documents/Carbon`, or a folder you choose, under its final name only when
it is complete:

- `2026-12-26 1000 Weekly Standup.md`: title, date, guests, model, and then
  `Me: …` and `Speaker 2: …` paragraphs. Many programs that make notes of a meeting read
  this.
- The same name with `.json`: every word with its time, speaker and track, for
  other programs.

"Me", "Speaker 2" and "Date" are English in these files whatever the language of the
windows is, and so they are in a copied transcript: other programs look for them. A window
translates them as it shows them (`say::person`), and a name that somebody types there is
kept as the English one if it is one of these.

**When you name a speaker after another program has read the file**, the file changes
and that program may not look again. So a setting decides when the file appears: as
soon as it is transcribed (the default), or after you press "Done".

**Names and terms** come from a list in Carbon and from the guests of the meeting.

## New versions

Decided and built on 27 December 2026. `app/src/update.rs` is Carbon's side of it.

Carbon says when there is a new version for your Olo, and installs it when you press
Install. It never installs anything by itself. Shelf, Datebook, Mailroom and Tickbox do
it in the same way, with the same words. One crate, `olo-app-update`, looks, downloads,
checks and installs for all five.

1. **Look.** Once a day, and at once after an update of Olo, Carbon asks GitHub for the
   list of its releases. While there is none for your Olo yet, it asks every hour. The
   window does this when it opens or comes to the front: the service sleeps when it has
   nothing to do, and isn't woken for this. The request says that Carbon asks, and
   nothing about you or your recordings. GitHub sees your internet address, as with any
   request.
2. **Choose.** A release is named after the Olo it was built for, with a number:
   `v2026.12.25-3`. Only those for the Olo you run count, and of those the highest
   number. Olo's installer writes down which release it installed. An Olo built from
   source has a note of the folder it was built in, and `git` says there which release
   was in it at that time. When that doesn't tell either, because the folder is gone for
   example, it is the Olo that this Carbon was built for. When there is nothing newer for
   that one but there is a Carbon for a newer Olo, Carbon offers it, and Install first asks
   whether your Olo includes that release. A Carbon built from source doesn't look, and
   has none of this in its menu.
3. **Tell.** A line at the foot of the window: "Carbon 2026.12.25-6 is available.", with
   Later, which hides the line until the next day, What's New, which opens the release's
   page, and Install. There is no notification.
4. **Download.** The archive for your processor, about 19 MB. It goes on after a break, and
   counts only when its SHA-256 is right. The line shows how far it is and has Stop.
5. **Try.** It is unpacked in a folder of its own. The new program has to start there and
   name the right version.
6. **Wait.** Until nothing is being recorded, transcribed or downloaded and no form is
   open. The line says what it waits for. The other apps put the new version in place
   first and then wait. Carbon's service becomes the new version as soon as it is there,
   and that has to be a quiet moment. The service only calls itself idle when a recording
   is whole and its transcript was asked for. If the window is closed while it waits,
   nothing is installed, and the line is there again the next time.
7. **Install.** The new files are copied beside the old ones and then renamed, the engine
   before the program and the program last. `install.sh` isn't used for this. It stays for
   installing by hand, and gets the same order.
8. **Go on.** The service starts itself again as the new version, as it does now. The window
   does so too, and shows the recording it showed.

Installing by hand in the middle of a recording does no harm either: the service holds on
to the `carbon-engine` it came with until it starts again.

When something fails before the program is renamed, for example because the disk is full,
the old version is still there and works. The line says why and has Try Again.

- **In the menu Carbon**, after About: Check for Updates… asks at once and always answers in
  an alert, also when there is no Carbon for your Olo yet. Until then the line says
  "Asking GitHub…". Check for Updates Automatically is on at first. When it is off,
  nothing is asked of GitHub unless you choose Check for Updates….
- **On the command line:** `carbon --check-update` prints what there is, for other programs,
  and `carbon --update` installs it and has the open window start again as the new version.
  While a recording is made or transcribed, it says so and changes nothing.
- **When Carbon can't write in its own folder**, because somebody installed it for the
  whole computer, the line has no Install.
- **What the checksum is worth:** it finds a damaged download. It doesn't help when
  somebody takes over the GitHub account, because they would change the checksum too. A
  signature made by the release workflow has the same weakness. One made with a key
  outside GitHub doesn't, but then every release waits for a person to sign it, also those
  that now follow a new Olo by themselves. So there is no signature. That is as safe as
  downloading the archive by hand. If signing comes later, it comes to all five apps.
- **What a release needs:** its page begins with what changed, which is the top part of
  `NEWS.md`.
- **Tests:** the crate has its own, against a stand-in for GitHub. Carbon has three on a test
  desktop: from Install in the middle of a recording to the same window as the new version,
  the commands, and leaving it off.

## Later

- An extension for Chrome that gives the names of the others in Google Meet.
- Text during the meeting.
- The graphics chip for local models.

## How it is tested

Headless Olo desktops, Olo's stand-in sound server, and stand-in
servers for each provider that also refuse, stall and break off. No test meets a
real provider. The scripts in `research/bench/` measure the models, with public
recordings.

# The windows, and what each does

[DESIGN.md](DESIGN.md) has the inside. The pictures are of the app on a test
desktop, with invented meetings. `tools/pictures` makes them.

## The main window

![A transcript](pictures/transcript.png)

A bar over the whole width, the recordings at the left and one of them at the
right.

| Part | Points |
| --- | --- |
| Window | 900 × 560 when it first opens |
| List | 232 wide, from 180 by dragging its edge |
| Smallest window | 411 × 230. With its frame that is a third of a 1280 × 800 screen |
| Times beside the lines | 52 wide |

- **The bar** has Record a Call and Record in a Room, and at the right what this
  month cost. A click on that opens Costs.
- **A row** has a second line with the time, and its length or what is going on:
  "transcribing 40%", "no transcript", "needs attention", "two transcripts".
  A right click chooses it, as in every list of Olo, and has Rename…, Transcribe With,
  Copy Transcript, Open File, Show File in Tracker and Delete…. What there isn't, such
  as a file, isn't on offer. While it is recorded there are only Rename… and Don't Keep
  This One…. All of it is in the menu bar too, with the same commands and keys. Deleting
  asks first.
- **The title and the buttons** stay in sight while the text scrolls, so that what plays
  can always be stopped. Where they would take more than two fifths of the page, in a low
  window or with a long title in a narrow one, they scroll along.
- **A line** is chosen when it is clicked, and plays from there when it is double-clicked.
  Play and Space begin at the chosen line, or else at the beginning. ⌘C copies the
  line, and Escape lets go of it. The line being spoken is marked in yellow. A right click
  chooses it too, and has Play from Here, Copy Line and Change Name…, which is for whoever
  says it. The text can't be selected, so Copy Line is the way to one sentence. The kit
  calls a press of any button a click, so what Carbon draws itself asks for the left one
  (`standard_click`).
- **A name** opens "Who Is This?" when it is clicked. The new name holds for every
  line of that speaker, and for the file. Each speaker keeps a colour. The people
  who were invited stand below the field, up to six. One click takes a name, and
  typing leaves the ones that fit.
- **What can't be transcribed** stands in the text as a grey line that says how
  long it is.
- **Done**, with a green tick, stands beside Copy when transcripts wait for that before
  they go to the folder. It is the default button: Return presses it.
- In a narrow window the list and the transcript take turns.

![A narrow window](pictures/narrow.png)

## A new version

![A new version](pictures/new-version.png)

A line at the foot of the window, only while there is something to say.

| When | The line says |
| --- | --- |
| A newer Carbon for this Olo | "Carbon 2026.12.25-4 is available." with Later, What's New and Install |
| The same, where Carbon can't replace itself | The same without Install |
| One for a newer Olo, where nothing tells which Olo is here | The same as for a newer Carbon, and Install asks first |
| Check for Updates… is asking | "Asking GitHub…" with Stop |
| It is on its way | "Getting Carbon 2026.12.25-4… 40%" with Stop, then "Installing Carbon 2026.12.25-4…" |
| Something else has to be over first | "Carbon 2026.12.25-4 is ready. It is installed when the recording is over." Or the transcript, a model's download, learning your voice, or an open form |
| It failed | "Carbon 2026.12.25-4 couldn't be installed: the disk is full. Nothing was changed." with Later and Try Again |

An Olo built from source can leave Carbon without an answer. Install then opens an alert:
"Does your Olo include release 2026.12.30?" It says that Carbon may not work properly
without that release. Its buttons are Install and Cancel, in that order. Return, Escape and
closing the alert are all Cancel.

Later is until the next day. A window narrower than 500 points has no room for the buttons
of the first three, and doesn't show them. Carbon ▸ Check for Updates… always answers, in
an alert, and Check for Updates Automatically turns the daily look off and on. A Carbon
built from source has neither. The words are those of `SPEC.md` in
[`olo-app-update`](https://github.com/florisvlasveld/olo-app-update), which five apps
share.

## Today's meetings

![A meeting of today](pictures/today.png)

With Datebook on the computer, today's meetings stand over the recordings. Without
it, or without meetings, the list has recordings only and no headings.

- **Which ones**: those with guests, a video link or a place. Most of what people have
  in a calendar is time they keep for themselves. All-day events and what was declined
  aren't there either.
- **How long**: until 15 minutes after the end, since a meeting may run late. The one
  that goes on says "now", the others when they begin. One that has a recording is only
  among the recordings. To record the rest of it as well, Record a Call takes the meeting
  that is going on.
- **How many**: the next five, in at most half of the height, and one in the smallest
  window.
- **Choosing one records nothing.** It shows the time, the place and the guests, with
  Record This Call and Record This in a Room. The likely one is the default: a call when
  the meeting has a video link.
- While a meeting is shown, the Record menu and the bar record that one. Otherwise
  Carbon takes the meeting that is going on, as it does for a call it notices.
- **With one other person** in the meeting, the page says that the other voice gets
  that name.
- The arrow keys go from the meetings to the recordings and back.
- **Rename…** has the meetings around the recording under the title: one click takes the
  title and the guests. Its file in the folder keeps its name.
- Carbon asks Datebook when the window opens, when Datebook changed something and
  when the day turns. After an answer it waits 20 times as long as that took, because a
  big calendar can take two seconds.

## While recording

![While recording](pictures/recording.png)

The bar shows a red light, the time, the title, a level for each track, Pause and
Stop. The new recording is what the window shows, and later its text will come
there. Every other recording can still be opened and read, and the window can be
closed: the service records. Playing is off, because what the computer plays is
recorded. Return presses neither button, so that a stray key ends no recording. ⌘. stops
it.

Record ▸ Microphone has a list of the microphones, with "The One Olo Uses" first.
One that was chosen and isn't connected stays in the list and says so.

A sign in the Deskbar shows a red light and both levels. The time is in its tip,
because the Deskbar shows only a picture. Its menu has Pause, Stop, Don't Keep
This One and Open Carbon.

## Your Voice

![Your Voice](pictures/voice.png)

Carbon ▸ Your Voice… says whether Carbon knows it and where it learnt it.

- **Talk for 30 Seconds** shows something to read aloud, in Dutch and English when
  Dutch is one of your languages, with the time and your level. What is said is
  deleted afterwards. Closing the window ends it.
- **Learn from a Call** takes your side of the newest call that still has its
  sound. Its tip names the call.
- When it heard too little, or more than one voice, it says so and learns nothing.
- "Who Is This?" for a speaker in a room has "Me" as its first name. The first time,
  Carbon asks whether it should remember your voice from there.

## Notifications

![Around a call](pictures/asks.png)

| When | Buttons |
| --- | --- |
| A call began: "“Weekly Standup” has started. Record it?" | Record, Not Now |
| A call began within 10 minutes after the last recording: "“Weekly Standup” goes on. Go on in the same recording?" | Go On, New Recording, Not Now |
| The recorded call is over. It counts down 10 seconds and stops | Keep Recording, Stop Now |
| The program listens again in those seconds: "Is this another meeting?" | New Recording, Same Meeting |
| Nobody can tell whether the call is over. The recording goes on | Keep Recording, Stop Recording |
| The transcript is ready | Show |
| A track is silent or gone, or the disk is almost full | |
| The recording ended by itself, or was cut off by a crash | Show |
| It isn't transcribed: why, and what to do | Try Again, Show |
| It would pass the limit | Transcribe Anyway, Show |
| No model is chosen | Choose a Model |

That a recording was cut off has a notification of its own. The one about its
transcript took its place at first, and nobody would have seen it.

## Two transcripts

![Two transcripts](pictures/two-dark.png)

Transcribe Again keeps the first result. A card says there are two, shows either
one, and keeps the one that is chosen.

Neither button is the default one, because the transcript that isn't kept is deleted.

## Models

![Models](pictures/models.png)

One row for each model. The dots are for the languages chosen at the top, and
pointing at them gives the figure and its source. Cloud models have their price
for an hour of a call and where the sound goes. Local ones have the time for a
meeting of 90 minutes, measured on this computer after the download, their size
and their memory. Under 660 points the figures stand under the name.

- **Set Up…** is there for a cloud model that Carbon can't use yet, and **Change…**
  for one that it can. Choosing a model that isn't set up opens it too.
- **A warning** stands under the chosen model when its provider may train on the sound and
  Carbon can't switch that off or see it. While it isn't chosen its small line says
  "May train on your sound". Set Up has the warning too, above the key.
- **The price** counts the list of names, for those that want more money for it.

## Set Up

![Set Up](pictures/set-up.png)

What the provider does with the sound comes first. Then the key, and for Google
the project, for Azure the name of the resource. Save asks the provider whether it is
right, and keeps nothing when it isn't. A key is never shown again: another one
can be typed over it, and Remove takes it out of the login keyring.

## Costs

![Costs](pictures/costs.png)

- **The month** is chosen at the top or by clicking a bar. "All months" adds
  everything up.
- **The total** stands beside the limit, if there is one. The limit is set at the
  bottom.
- **The table** has a line for each meeting and model: when it was, the sound
  that was sent, and the cost. Opening a line shows the recording.
- **Both sides of a call are sent, without the long silences.** So the sound can be
  more or less than the length of the meeting.
- **A recording that was deleted** stays in the list without its title.
- **Save as CSV** writes what the table shows. A title that a spreadsheet would
  take for a formula is made plain text.

The amounts are worked out from the price list, without tax. The provider's bill
is what counts, and the window says so.

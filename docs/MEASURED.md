# What was measured

How good the models are, who does what with your sound, and why Carbon works the
way it does. All of it is of December 2026.

"Measured" means tried with Carbon's own parts on a laptop with an Apple M1 Pro
under Linux, on the processor only, with public recordings. The scripts are in
`research/bench/`. Everything else is from the makers' pages or from others' tests,
with a link.

What came of it:

1. **The sound is cut at pauses before a local model sees it.** Uncut, every local
   model lost about half of the English in a Dutch-English recording.
2. **A small local model decides who spoke, also when a cloud model writes the words.** On
   the same words Google's speaker labels were right 77% of the time, the local
   ones 99%.
3. **Carbon records two tracks**, your microphone and what the computer plays. That
   gives "Me" for certain in every call.

## Dutch and English in one recording

30 sentences read aloud (FLEURS test set), Dutch and English by turns, 288
seconds, 629 words. Word errors, lower is better.

| Model | Whole file | Cut at pauses | English lost when uncut |
| --- | --- | --- | --- |
| Google `gemini-transcribe-1` (EU) | **6.2 to 6.4%** | not tested | 1 to 4 words |
| Cohere Transcribe 2 | 29.9% | **6.4%** | 164 of 325 words |
| Cohere Transcribe 2 Nano | 34.3% | 7.0% | 182 |
| Parakeet Ultra | 34.2% | 7.0% | 168 |

A local model that gets 35 seconds with both languages in it settles on one and
skips the other without saying so. Telling it the language doesn't help.

What this doesn't show: read speech is easier than a meeting, the test is
small (a difference of one or two points means nothing), and nobody switched
language inside a sentence. Real recordings have to confirm it.

### A list of names

The same recording with Parakeet Ultra, the local model that takes such a list.
Errors in 100 words:

| List | Errors |
| --- | --- |
| None | 7.0 |
| Nine names and terms that it had wrong without one | 6.4 |
| 216 terms that aren't in the recording | 7.0, and word for word the same text |

So a list helps a little and a long one does no harm. Most of the nine stayed wrong:
it only helps where the model nearly had the name.

## Who is speaking

Three real meetings from the AMI corpus, English, four people, one distant
microphone, 25 to 39 minutes each. Model: Nemotron 3 Diarization, 109 MB.

| Meeting | People found | Speech given to the wrong person | Audible speech without a speaker |
| --- | --- | --- | --- |
| EN2002b, 30 min | 4 of 4 | 0.8% | 7.7% |
| TS3003a, 25 min | 4 of 4 | 0.6% | 6.9% |
| ES2004c, 39 min | 4 of 4 | 0.3% | 4.9% |

The usual total error rate is 21 to 37% here. Most of it is pauses inside a turn
that the reference counts as speech. When people talk at once, the second voice
is often missed (3 to 11% of speech).

For the first 14 minutes of ES2004c, for each of the 1,897 words that Google
timed while the reference had a speaker:

| Labels from | Right |
| --- | --- |
| Google | 77.3% |
| Local model, nearest turn when none covers the word | **98.9%** |

That is one meeting. There was no Dutch recording with known speakers.

## Your own voice in a room

A model turns speech into 256 numbers, and the same person gives nearly the same
numbers again. It has to work across microphones: learnt close by, looked for
at a table.

14 people of the AMI corpus were learnt from 30 seconds at their own headset.
Then Carbon itself, with its own detector and diarizer, looked for each of them
in 10 minutes of 8 other meetings, recorded by one microphone on the table.

| | |
| --- | --- |
| People found in a meeting they were in | 24 of 25 |
| Somebody else called "Me" there | 0 of 25 |
| Somebody called "Me" in a meeting they weren't in | 0 of 85 |
| Of what a found person says: "Me" | 73% |
| given to somebody else while they speak alone | 0% |
| heard as nobody's by the diarizer, mostly pauses and edges | 19% |
| Of what is "Me", said by somebody else | 2% |

The likeness goes from -1 to 1. It was 0.59 to 0.85 for the people who were
found, and at most 0.43 for anybody else. Carbon takes a voice for yours from
0.60, or from 0.50 when it is 0.10 ahead of every other voice in the room. The one
who wasn't found spoke 59 seconds, and the diarizer had put them together with
somebody else.

- **How much speech it takes.** On the turns of the reference, learnt from 60
  seconds: with 6 seconds to go by 22 of 27 were found, with 12 seconds 25, with
  24 seconds all 27.
- **The microphone at your own headset isn't always yours alone.** In these
  meetings the headsets hear the neighbours too: in 6 of 8 the most frequent voice
  had only 53 to 72% of the speech. So Carbon learns from a call only when one
  voice has at least 80%.
- **The model** is ResNet34-LM of [WeSpeaker](https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34-LM)
  (27 MB, CC BY 4.0). CAM++ from the same makers was as good for the same people
  (0.60 to 0.82) and let others come closer (0.51 against 0.45). Comparing the voices
  of ten minutes takes 3 to 6 seconds.

**One voice for every language and every microphone.** The meetings above are all in
English, so this was measured apart: 14 Germans and 14 Finns who read aloud in their own
language and in English
([EMIME](https://www.emime.org/participate/emime-bilingual-database/the-emime-bilingual-finnish-english-german-english-database.html), at a headset and at a studio
microphone). Each was learnt from 30 seconds at the headset and looked for in 30
seconds of other sentences, among 41 other people. Likeness, with the lowest first and
the middle one after it:

| Learnt in | The same language, same microphone | Same language, other microphone | Other language, same microphone | Other language, other microphone |
| --- | --- | --- | --- | --- |
| English | 0.82, 0.94 | 0.82, 0.91 | 0.67, 0.82 | 0.64, 0.79 |
| Their own language | 0.87, 0.95 | 0.86, 0.93 | 0.76, 0.84 | 0.72, 0.82 |
| Half in each, heard in either | 0.83, 0.91 | 0.82, 0.89 | – | – |

- By Carbon's rule all 28 were found every time, also with 8 seconds to go by.
  Another language costs about 0.12 and another microphone about 0.03.
- One person of the 41 others could be taken for one of the 28 (0.61 and 0.62)
  when both read the same sentences in their own language.
- So nobody has to teach Carbon their voice for each language or microphone. A bit of both
  languages helps, and that is why the text to read is in Dutch and English for
  somebody who chose Dutch.

What this doesn't show: read speech in a studio is easier than a meeting. Dutch
wasn't in it. Olo's own clean-up of the microphone wasn't in between, and neither was a
Bluetooth headset, which has less of the high tones.

The scripts are `research/bench/voices.py` and `core/examples/voices.rs`.

## Finding the speech in a room

The first 14 minutes of ES2004c again, one microphone on the table. How many of
the 1,922 words Google heard fall outside the speech that Carbon would send:

| Found by | For a local model | For a cloud model |
| --- | --- | --- |
| Voice detector, as it comes | 63 | 41 |
| Voice detector, more sensitive | 34 | 22 |
| Diarizer | 6 | 0 |
| **Both, as Carbon does it** | **4** | **0** |

"I'll wait until you're all around" and "Okay. Welcome back everybody." were
among the 63. With both, the local models also lose fewer words of the mixed
recording: 7.0% wrong for Nano and for Parakeet Ultra, where the voice detector
alone gave 8.4 and 8.9%.

No stretch of speech without words was longer than 1.4 seconds there. So from
1.5 seconds Carbon takes it that words are missing.

## Sound on the disk

Opus at 24 kbit/s, which is about 8.6 MB an hour for each track, costs no
accuracy: 8.3 and 9.1% wrong words against 8.4 and 8.9% on the original sound.

## Recording

On a private PipeWire without hardware (`tools/sound-test`):

- What the computer plays goes on being recorded when another output becomes the
  default, as when a headset connects.
- When the sound server restarts, the recording goes on by itself, with silence
  for the time between.
- One program can be recorded alone. Music played by another was not in it at
  all. That stream ends when the output changes, so it has to be opened again.

## Speed and size on that laptop

Measured on 27 December with 192 seconds of sound in 32 parts, while other programs
used less than one core.

| Model | Download | Memory, at most | Speed | 90-minute call, both tracks |
| --- | --- | --- | --- | --- |
| Cohere Transcribe 2 | 2.35 GB | 3.1 GB | 10x | about 9 min |
| Cohere Transcribe 2 Nano | 528 MB | 1.3 GB | 43x | about 2 min |
| Parakeet Ultra | 740 MB | 3.6 GB | 29x | about 3 min |
| Nemotron 3 Diarization | 109 MB | 0.15 GB | 50x | 3 to 4 min |
| Silero voice detector | 1.2 MB | tiny | 800x | seconds |

**Parts side by side.** Since 27 December the engine writes a part on each fast core, 7
at once here. Before that all 7 worked on one part. The threads then wait for the
slowest of them at every step, thousands of times a part, and beside busy programs one
of them is always waiting for its turn. Seconds for writing those 192 seconds
(`research/bench/busy.py`):

| Model | One part at a time | Side by side | One at a time, beside 9 busy programs | Side by side, beside 9 |
| --- | --- | --- | --- | --- |
| Cohere Transcribe 2 | 36.6 | 18.5 | not measured | 33.3 |
| Cohere Transcribe 2 Nano | 6.5 | 4.4 | more than 120 | 10.8 to 12.4 |
| Parakeet Ultra | 14.1 | 6.7 | not measured | 14.7 |

These are one or two runs each. The busy programs stopped before the 120 seconds were
over, so it would have been more. Every word and time was the same in all of them. Each
part that is written at the same time takes memory of its own, 0.1 GB with the Cohere
models and 0.4 GB with Parakeet. The model itself is in memory once. With little memory
to spare the engine writes fewer parts at once, down to one, and then it is as slow as
before.

Finding who speaks when didn't get faster. It took 3.4 to 4 seconds, and 16 to 25 beside
9 busy programs. Nothing that was tried helped: fewer threads, both tracks at once,
shorter turns on the processor, or sleeping in place of waiting.

**Threads.** The engine takes one for each fast core it may use, 7 here (Olo keeps one
for its window server). This was measured with one part at a time, which is still how
a single short part goes. Everything from loading to the last word, for 32 seconds of
sound, five runs each during which other programs used less than one core
(`research/bench/threads.py`):

| Threads | Cohere Transcribe 2 | Cohere Transcribe 2 Nano |
| --- | --- | --- |
| 3 | 6.8 s | 2.7 s |
| 4 | 5.4 s | 2.2 s |
| 5 | 4.8 s | 2.2 s |
| 6 | 4.1 s | 2.0 s |
| 7 | 3.8 s | 1.9 s |

So 7 it stays. On a busy computer it was the other way round: with other programs
building and testing, four runs each of Cohere Transcribe 2 took 12.2 seconds (10.1 to
50.5) with 7 threads, and 6.3 (5.9 to 12.8) with 4. How busy it was differed from run
to run, so that is only an indication. The engine doesn't look at the load.

The last column is worked out, for 90 minutes of speech in total over both
tracks. The graphics chip was not tried: the shader compiler (`glslc`) isn't
installed. Somebody else found it hardly faster than
the processor on an M1 under Linux, for a language model.

## Local models

| Model | Licence | Dutch errors (FLEURS) | Takes a list of names | Languages |
| --- | --- | --- | --- | --- |
| [Cohere Transcribe 2](https://github.com/handy-computer/transcribe.cpp/blob/main/docs/models/cohere-transcribe-2.0.md) | Apache 2.0 | 4.5% | no | 14 |
| [Transcribe 2 Nano](https://github.com/handy-computer/transcribe.cpp/blob/main/docs/models/cohere-transcribe-2.0-nano.md) | Apache 2.0 | 5.4% | no | 14 |
| [Whisper large-v3](https://github.com/handy-computer/transcribe.cpp/blob/main/docs/models/whisper-large-v3.md) | not checked | 5.4% | yes | 99 |
| [Parakeet Ultra](https://github.com/handy-computer/transcribe.cpp/blob/main/docs/models/parakeet-ultra.md) | CC BY 4.0 | 6.7% | yes | 25 |

[transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) (MIT, version
0.6.0 of 7 December) runs all of these, the diarizer and the voice detector. It
builds in under a minute and works with 16K pages. It is a young library,
so its version gets pinned. Its `catalog/` lists size, licence, languages and
accuracy per language for each model as JSON. Carbon can fill its own model list
from that.

Models that transcribe and label speakers in one go (MOSS, VibeVoice) are much
weaker in Dutch, 14 to 16% on the public leaderboard.

## Cloud models

Price per hour of sound, one track. A call has two tracks. Read on 26 December
2026.

| Provider | Price | with names | Dutch and English mixed | List of names | Sound goes to |
| --- | --- | --- | --- | --- | --- |
| [Google Transcribe 1](https://docs.cloud.google.com/gemini/platform/models/gemini/transcribe-1) | $0.19 | the same | yes, measured | 1,000 | EU |
| [Azure MAI-Transcribe 2.5](https://learn.microsoft.com/en-us/azure/ai-services/speech-service/mai-transcribe) | $0.10 | the same | automatic | 10,000 words | the region of your resource |
| [AssemblyAI STT 3.7](https://www.assemblyai.com/pricing) | $0.21 | $0.26 | yes, they say | 1,000, of 6 words | EU |
| [ElevenLabs Scribe v3](https://elevenlabs.io/pricing/api) | $0.20 | $0.25 | second language setting | 1,000, of 5 words | US, EU only with Enterprise |
| [Deepgram Nova-3](https://deepgram.com/pricing) | $0.31 | $0.39 | yes, they say | 500 tokens in all | EU |
| [Reson8](https://www.reson8.dev/pricing) | €0.18 | | per sentence | 250 | Netherlands, nothing kept |
| [Soniox](https://soniox.com/pricing) | about $0.10 | | yes, they say | about 10,000 characters | EU on request |
| [Mistral Voxtral](https://docs.mistral.ai/models/voxtral-small-transcribe-3-1) | $0.24 | | 2 to 5 languages | yes | EU, no word times |
| [OpenAI](https://developers.openai.com/api/docs/pricing) | $0.27 | | hints | yes | EU through sales |

Carbon has the first five. Azure's is a preview, and its price is an offer until
the end of 2026. What it costs after that isn't published.

### Who trains on the sound

| Provider | By itself | What Carbon does |
| --- | --- | --- |
| Google | No. A copy can be in a cache for 24 hours, which a project can switch off | Nothing is needed |
| Azure | [No, and it keeps neither the sound nor the words](https://learn.microsoft.com/en-us/azure/foundry/responsible-ai/speech-service/speech-to-text/data-privacy-security) | Nothing is needed |
| AssemblyAI | Yes, but [never with what is sent to its servers in the EU](https://www.assemblyai.com/docs/data-retention-and-model-training) | It knows only the EU address. It deletes the transcript, and the sound with it, as soon as it has the words. Otherwise the sound stays up to 48 hours and the words 30 days |
| Deepgram | [Yes, unless a request says no](https://developers.deepgram.com/docs/the-deepgram-model-improvement-partnership-program) | Every request has `mip_opt_out=true`. The price stays the same |
| ElevenLabs | Yes, unless the person switches off "Improve the models for everyone" in their account | **It can't do that and can't see it.** Set Up warns, and so does Models when it is chosen. It deletes the transcript there |

None of the four with a key was tried for real: there were no keys. How they are
asked comes from their documentation, and the tests use a stand-in that answers as the
documentation says. Whether an AssemblyAI key made in the American dashboard also
works in the EU isn't said there.

### Quality of the cloud models

The dots compare wrong words in 100 on one test, FLEURS, because figures of
different tests can't be compared. No single source has them all:

- **Google**: its own figures of December 2026.
- **AssemblyAI, ElevenLabs, Deepgram**: [AssemblyAI's comparison](https://www.assemblyai.com/benchmarks)
  of November 2026. It is one of the three itself, and it measured the versions for
  live sound, which do a little worse than those for recordings.
- **Azure, and English for those three**: [a test by Techsy](https://techsy.io/en/blog/best-speech-to-text-apis)
  of December 2026, with only 12 sentences for each language. For AssemblyAI and
  ElevenLabs it had the version before.

Techsy gives Google 4.0 for Dutch and 2.7 for English, and Google itself 4.2 and 2.7. So
the sources can stand side by side, roughly. Dutch: Azure 3.6, Google 4.2,
ElevenLabs 5.1, AssemblyAI 5.6, Deepgram 11.8.

### Google in detail

- Address: `aiplatform.eu.rep.googleapis.com`, location `eu`, model
  `gemini-transcribe-1`, method `generateContent`. It works with the login of
  `gcloud`.
- 288 seconds of sound took 5 seconds, 14 minutes took 13.
- [Speaker labels](https://docs.cloud.google.com/gemini/platform/models/gemini/transcribe-1)
  work up to 15 minutes. Longer sound gives no error, and
  [one test](https://computingforgeeks.com/gemini-transcribe-1-api-test/) lost a
  speaker that way. Word times work up to 8 hours.
- Without word times, someone saw
  [speech after a minute of silence disappear](https://discuss.ai.google.dev/t/212511).
  Always ask for them.
- `generateContent` stores nothing by itself. The newer Interactions API keeps
  data for 7 days unless told not to. Requests can be cached for up to 24 hours,
  which can be switched off per project.
- The older Speech-to-Text (Chirp 3) costs $0.96 an hour, has no speaker labels
  for Dutch and picks one language per recording. It isn't worth supporting.

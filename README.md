<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-white.svg">
    <img src="docs/images/logo-black.svg" alt="Penelope" width="480">
  </picture>
</h1>

English | [日本語](README.ja.md)

Penelope is a general-purpose, local, two-way translation app that lets people who speak different languages just keep talking. What you say is translated entirely on your own computer and shown at once in the other person's language.

Translation makes mistakes. But if you wait for the right translation, the conversation stops while you wait. So Penelope shows you what it has at blazing speed, including the fact that it may be wrong. It marks words it is not sure it heard, and when another translation seems likely, it adds it after "Maybe".

The rest is left to the quick back-and-forth between people. If something looks odd, ask. If it didn't come across, say it another way. **In other words, Penelope supports what people already do in everyday conversation, so that it comes just as naturally between different languages.**

If you got one part wrong, repeat the sentence with the fix, such as "No, I mean the meeting starts at four." In most cases Penelope marks the earlier line as said again and translates what follows with the corrected line in mind. It picks up the background from the documents and dictionaries you already have, so there is no need to type in terms one by one.

![Aoi and Ben talking. "Hake" is heard as "hate" and gets a dotted underline. Ben says it again, the earlier line is marked as said again, Aoi checks what Ben meant, and they understand each other](docs/images/conversation.webp)

The voices are synthetic. The video is not sped up. We chose a word that is easy to mishear.

## What makes Penelope different

**Your own documents and dictionaries become the context of the conversation.** Add meeting papers, articles, books or your own glossary, and Penelope uses the names and technical terms in them both to hear and to translate.

**Connected people share that context.** The titles and main terms of the materials each person has chosen, and the terms that come up as you talk, help everyone's speech recognition and translation. If your own materials have the same term, your translation is used.

It brings this together with three other things in one app:

- **Local.** Speech recognition and translation both run on your computer. It works without a GPU, and you need no translation service subscription.
- **Two-way.** Each person speaks and reads their own language. You connect with an invitation code.
- **Fast.** Penelope puts keeping the conversation going ahead of capturing every nuance.

## What it does

- **Turns what you say into the other person's language.** You can speak Japanese, English, Chinese, Korean and 15 European languages, and read 53. Latvian, Lithuanian, Slovenian and the 34 read-only languages are experimental.
- **Keeps your voice on your computer.** Speech recognition and translation both run locally.
- **Uses your own documents.** Add books or handouts, and Penelope uses them to hear and translate names and terms correctly. You can search inside them too.
- **Uses your own dictionaries.** Add tables, Yomitan dictionaries or dictionary PDFs, and Penelope uses their translations.
- **Connects with an invitation code.** What is sent is the text of what you say and its translation, your name and language settings, the titles of your topic materials, terms and names taken from them, and terms that come up in the conversation with their translations. It is encrypted, and your voice and the text of the materials are never sent. You can turn off sharing titles and terms. When someone new joins with your code, you are asked whether to let them in.
- **Recognises people you have met.** With no account and no email address, the next time you meet it says "Same as before". It can only confirm that it is the same app, so before an important conversation you can both read a 6-digit number aloud on a call. Terms that came up between the two of you stay on your two computers and are used the next time. Both sides need version 1.1.0.
- **Lets you correct yourself.** Repeat the same sentence with one part fixed, starting with something like "No, I mean ...", and the earlier line is dimmed and no longer used as context for later translations. If you put it in completely different words, Penelope treats it as a new line and translates it as such. At first this reaches back up to 3 of your own lines within 25 seconds. You can change how far in the settings.
- **Reviews earlier translations.** While you are not speaking, Penelope translates your short lines again in light of what was said next. Only when the meaning changes, it adds the new translation after "Maybe" below the first one, on everyone's screen. It looks back up to 6 lines and 40 seconds. It does not catch everything, and a suggestion can be wrong.
- **Marks words it may have misheard.** Words it is not sure about get a dotted underline. This works for Japanese, English and the 15 European languages with the recommended speech models. An underlined word can be right, and a word with no underline can still be wrong.
- **Works over Meet, Discord or a stream.** A subtitles-only window can be laid over video with OBS or similar.
- **Keeps a record.** What was said and its translation are saved on your computer as XLIFF, a translation file format.

![The subtitles-only window. The green background is removed in OBS](docs/images/overlay.webp)

## How to use it

1. Download the file for your computer from [Releases](../../releases). Extract the zip on Windows and Mac. On Linux, install the package as shown below.
2. Open `Penelope`. It is not signed yet, so you will see a warning the first time. "Read me first.txt" in the zip explains how to open it.
3. Choose your name, your language and your microphone, then press Start. The first time only, 0.9 to 1.6 GB of speech and translation parts are downloaded.
4. On the Connect page, copy the invitation code and send it. The other person pastes it into their app and presses Join.
5. Start talking, and your words appear in the other person's language.

| | You need |
|---|---|
| Windows | Windows 10 or 11 (64-bit, CPU with AVX2), 8 GB of memory, 3 GB of free space |
| Mac | Apple Silicon, macOS 14.2 or later |
| Linux (experimental) | 64-bit (x86-64) CPU with AVX2, 8 GB of memory or more, 3 GB of free space, glibc 2.35 or later, WebKitGTK 4.1 |

| Linux distribution | How to install |
|---|---|
| Arch, CachyOS, Manjaro | `sudo pacman -U ./penelope-*-x86_64.pkg.tar.zst` |
| Ubuntu 22.04+, Debian 12+, Linux Mint 21+ | `sudo apt install ./penelope_*_amd64.deb` |
| Fedora | `sudo dnf install ./penelope-*.x86_64.rpm` |
| openSUSE | `sudo zypper install --allow-unsigned-rpm ./penelope-*.x86_64.rpm` |
| Others | Extract `penelope-*-linux-x86_64.tar.gz` and open `penelope` inside |

The Help page in the app has the details.

## Core concept

- Don't try to translate nuance in real time.
- Settle the context, and keep updating it.
- Then translate at blazing speed.

## Philosophical background

The ideas that inspired Penelope:

- Hiroki Azuma's reading of Derrida, especially his discussion of correctability
- The later Wittgenstein's account of language games
- Jacques Derrida's discussion of communication without presence in *The Post Card*
- Richard Rorty's view that what matters in communication is that it continues, not that it reaches a final decision

## Development

- Building: [docs/build.md](docs/build.md) (Japanese)
- Checks: `scripts/check.sh`, the same locally and in CI. See [docs/checks.md](docs/checks.md) (Japanese)

The conversion rules and term tables used in the released app are not public. This source builds and runs with a small set of sample rules, but its translations are not as good as the released app's.

## What it is built on

Built with PLaMo

Translation uses PLaMo 3 Translate; speech recognition uses Haas-ja, Parakeet TDT and SenseVoice. Each model has its own terms, and PLaMo has conditions for commercial use. Sources and licences for the models, dictionary data and programs are in [lib/mac/licenses](lib/mac/licenses) and [rs/kisoku/NOTICE.txt](rs/kisoku/NOTICE.txt).
`rs/dokusho/assets/freq_en.tsv` and `freq_ja.tsv` were made from [wordfreq](https://github.com/rspeer/wordfreq) by Robyn Speer and are under CC BY-SA 4.0.

The source code of Penelope is under the [Apache License 2.0](LICENSE). It does not cover the data above, the unpublished rules or the models. See [NOTICE](NOTICE).

Product number: ILBZ-0001

## Special Thanks

- Hiroki Fujihashi
- Takashi Akaniwa

---

Penelope is free to use. If you find it useful, I would be glad if you [supported its development](https://github.com/sponsors/illbouze1994).

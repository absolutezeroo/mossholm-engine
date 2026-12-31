---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-25)
date: 2026-12-25
decision-makers: project owner
consulted: Claude agent (documentation of NeoForge, Vintage Story, Luanti, Fluent, Unicode CLDR)
---

# ADR-0073: Texts are keys, found in one language file per pack and language

## Context and problem statement

Every text the game shows is written in English where it is used: in Rust for the menus, and in the packs' own files for their settings, actions and screens. The project is an engine for people who make games: they must be able to translate their game and the engine's own words, and a mod must bring its languages with it. No pack ships a setting or an action yet, so taking the texts out of those formats costs nothing today, and would break every pack once others write some. How does a text find its words?

## Decision drivers

- A translator works on files, without Rust and without touching a pack's rules.
- A pack can be translated by someone else than its author.
- A missing translation never leaves a blank or stops the game.
- A pack is untrusted: its files are bounded, and it does not change the engine's words.
- No new dependency; the formats stay those the project already reads (RON).

## Considered options

1. **Keep the texts where they are**, and add translated copies of each pack file.
2. **Keys and flat files, written here**: a key table per language with positional arguments and plural forms.
3. **Fluent** (`fluent-bundle` 0.16, `.ftl` files).
4. **The English text is the key**, as gettext and Luanti do.

## Decision

Chosen option: **2**, because it is what the arguments already sent by the server need (a key and a list, ADR 0031), and because one small format, checked by our own code, does what the interface asks for.

> Summary: in the context of an engine whose games and mods are made and translated by others, facing texts written in code and in rule files, we choose keys found in one RON file per pack and language, read by the client alone, to make every word translatable without a protocol or a content change, accepting that a text is no longer read where it is used.

**File.** `assets/lang/<code>.ron` of a pack: `en.ron`, `pt_br.ron` (2 to 16 of `[a-z0-9_]`).

```ron
(
    name: "English",
    plural: One,
    texts: {
        "my_mod.setting.glow": "Glow",
        "my_mod.greeting": "Welcome, {0}!",
    },
    plurals: {
        "my_mod.found": (one: "{0} mark found", other: "{0} marks found"),
    },
)
```

**Keys** are `pack.path`, whole wherever they are written, so a search finds them. What a pack declares has a key made from its name, and no text field any more:

| What | Key |
|---|---|
| A setting (`client_settings.ron`) | `<pack>.setting.<name>`, `.doc` for its explanation and `.unit` (both optional), `.choice.<option>` |
| An action (`client_actions.ron`) | `<pack>.action.<name>` |
| A fixed text of a screen (ADR 0071) | any key, written in the look: `Text(text: "my_mod.screen.press.title")` |
| A command's reply (ADR 0031) | the key and arguments the server sends, as today |
| A block or an item, once one has a name on screen | `<pack>.block.<name>`, `<pack>.item.<name>` |

A pack's `title` stays in its `pack.ron`: it is a name.

**Arguments** are `{0}` to `{7}`, as many as a reply carries, put in once: an argument that holds `{1}` stays as it is. Any other brace is a brace. A text that names an argument it is not given (a mistake in a translation, a server of another version) is passed over as if it were missing.

**Plurals.** A text of `plurals` takes the form of its first argument, by the rule the file names, among a closed list taken from the CLDR for whole numbers. `other` is compulsory and stands for any form left out. Whether a text is counted is each language's own business: the code that says it does not change. A text with two numbers counts by its first one.

**Fallback.** The language chosen, then English, then the key itself with its arguments. The engine pack's English is also built into the game, for a content folder that has none and for the server's own console, which speaks English.

**Who words what.** A key's own pack has the last word on it. Another pack may give only the texts it leaves out in that language: this makes translation packs possible and keeps a mod from changing what the engine says (a button that lies about what it does).

**Who loads them.** The client alone, like the rest of `assets/`: they are in neither the content hash nor the snapshot, and nothing new is on the wire. The server keeps sending keys. When it sends a mod's assets (roadmap C5), the language files go with the looks, under the same checks.

**The language** is a setting of `client.ron` (`interface.language`), `en` by default, chosen in the options among the languages found. It applies at once.

**Errors.** Sizes, counts, lengths and characters are checked while a file is read; a key given twice is refused. A file that breaks a rule is left out alone, with its place in the log: a translation never stops the game. `cargo xtask content-report` fails on such a file, and names the missing keys, the unknown ones, and arguments that differ from the English text's.

**While developing**, F3+L reads the files again. A file that no longer holds keeps its last good words.

**What stays in English**: the logs, the F3 tools, the comments of `client.ron`, and the technical cause that ends some messages (what the system, a parser or the world store said). So do the names and descriptions the server sends inside a reply: roles, capabilities, the help line of a command.

### Consequences

- Positive: a translation is one file, by anyone, in the pack or in another one.
- Positive: neither the protocol nor the content hash changes, now or when a language is added.
- Negative: a text is read in another file than the code that shows it. A test proves that each key the engine names has its English text, and that no English text is left without a use.
- Negative: no genders, no nested messages, no formatting of numbers or dates. A language file can say `{0}` where it wants, no more.
- What changes: a player-facing text of the engine is a key of `content/mossholm/assets/lang/en.ron` (`crates/game_client/AGENTS.md`); a pack format never holds a text.

### Confirmation

`game_content/src/lang/tests.rs` (format, bounds, fallback, plurals); `game_client/src/texts/tests.rs` (every key named has a text, every text is used); `cargo xtask content-report` for the packs. To question again if translators need what the format cannot say: then Fluent, whose files can be made from these.

## Pros and cons of the options

### 1. Translated copies of the pack files
- Pro: nothing to build.
- Con: a copy also holds the rules (ranges, defaults, keys), which then disagree; the menus are not covered.

### 2. Keys and flat files
- Pro: the shape most game modders know. Minecraft: one JSON map per namespace and language, positional `%1$s`, back to `en_us` then to the raw key ([NeoForge](https://docs.neoforged.net/docs/1.21.8/resources/client/i18n)). Vintage Story: one JSON map per domain, `.reload lang` while developing ([wiki](https://wiki.vintagestory.at/Modding:Content_Mods), [API](https://apidocs.vintagestory.at/api/Vintagestory.API.Config.Lang.html)).
- Pro: about 400 lines, no dependency, the arguments of our wire as they are.
- Con: plural rules to keep ourselves; ten cover the languages games are most often translated to, for whole numbers ([CLDR](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html)).

### 3. Fluent
- Pro: made for the hard cases: named arguments, plurals, genders, terms.
- Con: a second syntax beside RON, several crates (its plural rules and language tags among them), and its own functions and references to bound against a hostile file. Most of it for an interface of short labels.
- Con: named arguments do not fit the replies, which send a list.

### 4. The English text as the key
- Pro: the code reads well, and nothing is missing in English. Luanti does so, with `.tr` files and, since 5.10, gettext's `.po` and its plurals ([docs](https://docs.luanti.org/for-creators/translation/mods-and-games/)).
- Con: correcting an English text loses its translations; the same word used twice cannot be translated in two ways; our replies already have keys.

## Open points and references

- A key's picture inside a sentence: none today. Colours and pictures of items: the amendment of 2026-12-31.
- The names of keyboard keys come from the system's layout or from Bevy's names, in English.
- The font shows Latin, Greek and Cyrillic letters: a language in another script needs one, which a pack cannot bring yet.
- Texts right to left: Bevy's text shapes them, no layout is mirrored.

## Amendment of 2026-12-31: roles and pictures

A text may have words of a role, `<warning>..</>`, whose colour is the theme's (`roles` of `assets/ui/theme.ron`, open names), the picture of an item, `<item:ns:thing>`, and its name in the reader's language, `<name:ns:thing>`; `{0}` may stand for the item. They are the text's alone: what is put in it is shown as it is, so neither a player's name nor a script's words can pass for a warning. What is not one of them stays as it is written, so no text there was changes. An item without a picture is said by its name. A look gives a text its arguments itself, `with`. Reasons, and what was left out: `docs/specs/rich-text.md`.

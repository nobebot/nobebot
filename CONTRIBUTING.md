# Contributing

Thank you for your interest in NobeBot.

> **We cannot merge code from others yet.** The [contributor license agreement](CLA.md) is
> a draft that a lawyer still has to check. Until then, reports about problems and ideas
> help the most.

## Problems and ideas

Open an issue. Say what you did, what happened and what you expected, together with the
version, the system and the engine. The page **About** in the settings shows the first two.
Leave out keys, passwords and private files.

Report security problems privately, see [SECURITY.md](SECURITY.md).

## Why there is an agreement

NobeBot is source-available under the
[PolyForm Noncommercial License 1.0.0](LICENSE), and there will be
[commercial licenses](COMMERCIAL.md) as well. Both can only cover code that NobeBot has the
rights to. So every contributor allows the use of their work under both. You keep the
copyright to your work, and may use it anywhere else.

## Pull requests, once the agreement is final

1. For anything bigger than a small fix, open an issue first.
2. Read [CLA.md](CLA.md), and accept it in your first pull request in the way it says.
3. Only send work that is yours. Name everything that comes from others, with its source
   and license, also if you have changed it. Do not copy code, texts or artwork from other
   apps.
4. Write code, comments, commit messages and documentation in English.
5. Run the checks before you push:

   ```sh
   npm ci
   npm run check:plugin
   npm run test:plugin
   npm run licenses -- --check
   npm run test:shapes
   npm run build
   cd src-tauri
   cargo fmt --check
   cargo clippy --all-targets --locked -- -D warnings
   cargo test --locked
   ```

The files in `assets/` have [a license of their own](assets/LICENSE.md). It says how you may
use them to prepare a contribution.

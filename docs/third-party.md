# Third-party material

## License texts in the installers

Every installer puts a folder `licenses` next to the files of the app:

| File | What is in it |
| --- | --- |
| `nobebot.txt`, `nobebot-artwork.md` | The licenses of NobeBot and of its artwork |
| `third-party.txt` | Everything that is built in, with licenses, sources and texts |
| `appimage.txt` | Only in the AppImage: the texts for its system libraries |

`src-tauri/licenses/third-party.txt` is written by a script. After changing `Cargo.lock` or
`package-lock.json`, run `npm run licenses` and commit the result. CI fails if it is not up
to date. A new library without a license text stops the script, until its text is in
`src-tauri/licenses/texts`.

`src-tauri/licenses/appimage.txt` is written by hand. Look at it again when the AppImage is
built on another version of Ubuntu, or with another version of the Tauri command line.

## Lobe Icons

The logos in `src/panel/logos.ts` are drawings from
[Lobe Icons](https://github.com/lobehub/lobe-icons) 1.107.0. The logos themselves
are trademarks of their owners. NobeBot shows them only next to the names of models
and engines, such as Codex, and is not connected with or approved by these companies.
If a company asks for it, its logo is removed.

```text
MIT License

Copyright (c) 2023 LobeHub

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Libraries for downloads

The app has these built in, for downloading and unpacking the programs of the
providers and the skills from GitHub.

| Library | License |
| --- | --- |
| [ureq](https://github.com/algesten/ureq), [flate2](https://github.com/rust-lang/flate2-rs), [tar](https://github.com/composefs/tar-rs) | MIT or Apache-2.0 |
| [rustls](https://github.com/rustls/rustls) | Apache-2.0, ISC or MIT |
| [rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier) | MIT or Apache-2.0 |
| [AWS-LC for Rust](https://github.com/aws/aws-lc-rs) | ISC, Apache-2.0 and others, see its repository |
| [webpki-roots](https://github.com/rustls/webpki-roots) | CDLA-Permissive-2.0 |

The programs of the providers are not part of NobeBot. Each user gets them from their
publishers, under their terms.

## lucide-animated

Most of the movements in `src/panel/icon-moves.ts` are based on
[lucide-animated](https://github.com/pqoqubbw/icons) at the commit `c7324af`. There,
they are for React and Motion. Here, they are written anew for the browser itself. The
icons are from [Lucide](https://lucide.dev), which NobeBot has as a library.

```text
MIT License

Copyright (c) 2024-2026 pqoqubbw

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

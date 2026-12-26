# Third-Party Licenses

Aka's own source code is licensed under [LICENSE](LICENSE) (`MITNC-1.0`). Third-party libraries and runtime components bundled with or linked into Aka remain governed by their respective upstream licenses.

## Mozilla Public License 2.0 (MPL-2.0) Components

The Windows Rust dependency graph includes five unmodified crates licensed under the [Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/). In accordance with MPL 2.0 Section 3.2, their source code is available from crates.io at the exact versions locked in `Cargo.lock`:

| Crate | Version | License | Source |
|---|---|---|---|
| `cssparser` | 0.38.0 | MPL-2.0 | https://crates.io/crates/cssparser/0.38.0 |
| `cssparser-macros` | 0.7.1 | MPL-2.0 | https://crates.io/crates/cssparser-macros/0.7.1 |
| `dtoa-short` | 0.3.5 | MPL-2.0 | https://crates.io/crates/dtoa-short/0.3.5 |
| `option-ext` | 0.2.0 | MPL-2.0 | https://crates.io/crates/option-ext/0.2.0 |
| `selectors` | 0.41.0 | MPL-2.0 | https://crates.io/crates/selectors/0.41.0 |

## Microsoft WebView2 Loader

Windows portable builds include `WebView2Loader.dll` (provided via `webview2-com-sys 0.39.1`), which is redistributed under the Microsoft WebView2 SDK License Terms.

## Other Rust Dependencies

All remaining crates in `aka-core/Cargo.lock` and `aka-pet/Cargo.lock` are licensed under permissive licenses (`MIT`, `Apache-2.0`, `BSD-3-Clause`, `Zlib`, `Unicode-3.0`, `Unlicense`, `0BSD`, `CC0-1.0`, `BSL-1.0`, or dual/multi-license combinations thereof). Exact versions and checksums are recorded in `aka-core/Cargo.lock` and `aka-pet/Cargo.lock`.

## http-body 1.1.0 (MIT)

Copyright (c) 2019-2026 Sean McArthur & Hyper Contributors

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.

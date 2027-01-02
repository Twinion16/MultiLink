# Third-Party Notices

## Optional Wintun runtime (Windows amd64)

This tree contains no Wintun DLL, driver, header, or third-party binding
source. The opt-in wrapper uses the published 0.14.1 API. The signed
[official builds](https://www.wintun.net/) have separate terms from the
GPLv2 source. The [official Wintun license section](https://git.zx2c4.com/wintun/about/#license)
identifies the license in the signed distribution as the source of the
prebuilt terms. For version 0.14.1 use the original `wintun/LICENSE.txt`
in the archive published by WireGuard on [wintun.net](https://www.wintun.net/).

Before packaging, verify the original archive, its exact LICENSE.txt and the
amd64 image against the recorded M0 hashes. Include the full original license
and proprietary notices with the distribution. Ship only the unchanged
signed binary alongside software using the permitted header API. The
prebuilt terms restrict standalone redistribution, modification, reverse
engineering, derivative works and promotional use of the project names.
Obtain the required prior written permission for any use outside the grant.
On termination stop distribution and use and delete all copies.

## Rust dependencies

MultiLink itself is licensed under **MIT OR Apache-2.0** with copyright holder
**MultiLink contributors** (see `LICENSE-MIT` and `LICENSE-APACHE`).

This file inventories the third-party Rust crates selected by the workspace
dependency graph for Windows (`x86_64-pc-windows-msvc`) and Linux
(`x86_64-unknown-linux-gnu`), with normal, build and dev edges. The table is checked by `scripts/check-licenses.ps1`
against `cargo tree --workspace --locked` and must be updated whenever
dependencies change. License texts are distributed with each crate in the
Cargo registry and in `Cargo.lock`-pinned source packages.

The current dependency set uses only permissive licenses: MIT, Apache-2.0,
Unlicense, Unicode-3.0, BSD-2-Clause, BSD-3-Clause, and NCSA (libfuzzer-sys only). No GPL, AGPL, LGPL,
SSPL, or other copyleft dependency is currently included in the build graph.
Dev-only crates (`criterion`, `proptest`) and their transitive dependencies are
included because test and benchmark builds compile them.

| Package | Version | License |
| --- | --- | --- |
| `aead` | `0.6.1` | MIT OR Apache-2.0 |
| `alloca` | `0.4.0` | MIT |
| `anes` | `0.1.6` | MIT OR Apache-2.0 |
| `anstream` | `1.0.0` | MIT OR Apache-2.0 |
| `anstyle-parse` | `1.0.0` | MIT OR Apache-2.0 |
| `anstyle-query` | `1.1.5` | MIT OR Apache-2.0 |
| `anstyle-wincon` | `3.0.11` | MIT OR Apache-2.0 |
| `anstyle` | `1.0.14` | MIT OR Apache-2.0 |
| `anyhow` | `1.0.105` | MIT OR Apache-2.0 |
| `arbitrary` | `1.5.0` | MIT OR Apache-2.0 |
| `autocfg` | `1.5.2` | Apache-2.0 OR MIT |
| `bitflags` | `2.13.2` | MIT OR Apache-2.0 |
| `blake2` | `0.11.0` | MIT OR Apache-2.0 |
| `block-buffer` | `0.12.3` | MIT OR Apache-2.0 |
| `cast` | `0.3.0` | MIT OR Apache-2.0 |
| `cc` | `1.15.0` | MIT OR Apache-2.0 |
| `cfg-if` | `1.0.5` | MIT OR Apache-2.0 |
| `cfg_aliases` | `0.2.2` | MIT |
| `chacha20` | `0.10.2` | MIT OR Apache-2.0 |
| `chacha20poly1305` | `0.11.0` | Apache-2.0 OR MIT |
| `ciborium-io` | `0.2.2` | Apache-2.0 |
| `ciborium-ll` | `0.2.2` | Apache-2.0 |
| `ciborium` | `0.2.2` | Apache-2.0 |
| `cipher` | `0.5.3` | MIT OR Apache-2.0 |
| `clap_builder` | `4.6.10` | MIT OR Apache-2.0 |
| `clap_derive` | `4.6.9` | MIT OR Apache-2.0 |
| `clap_lex` | `1.1.2` | MIT OR Apache-2.0 |
| `clap` | `4.6.10` | MIT OR Apache-2.0 |
| `cmov` | `0.5.4` | Apache-2.0 OR MIT |
| `colorchoice` | `1.0.5` | MIT OR Apache-2.0 |
| `core_detect` | `1.0.0` | MIT/Apache-2.0 |
| `cpufeatures` | `0.3.2` | MIT OR Apache-2.0 |
| `criterion-plot` | `0.8.2` | Apache-2.0 OR MIT |
| `criterion` | `0.8.2` | Apache-2.0 OR MIT |
| `crypto-common` | `0.2.2` | MIT OR Apache-2.0 |
| `ctutils` | `0.4.9` | Apache-2.0 OR MIT |
| `curve25519-dalek-derive` | `0.1.1` | MIT/Apache-2.0 |
| `curve25519-dalek` | `5.1.0` | BSD-3-Clause |
| `digest` | `0.11.3` | MIT OR Apache-2.0 |
| `either` | `1.19.0` | MIT OR Apache-2.0 |
| `find-msvc-tools` | `0.1.18` | MIT OR Apache-2.0 |
| `getrandom` | `0.4.4` | MIT OR Apache-2.0 |
| `half` | `2.7.1` | MIT OR Apache-2.0 |
| `heck` | `0.5.0` | MIT OR Apache-2.0 |
| `hybrid-array` | `0.4.16` | MIT OR Apache-2.0 |
| `inout` | `0.2.6` | MIT OR Apache-2.0 |
| `is_terminal_polyfill` | `1.70.2` | MIT OR Apache-2.0 |
| `itertools` | `0.13.0` | MIT OR Apache-2.0 |
| `itoa` | `1.0.19` | MIT OR Apache-2.0 |
| `jobserver` | `0.1.36` | MIT OR Apache-2.0 |
| `libc` | `0.2.192` | MIT OR Apache-2.0 |
| `libfuzzer-sys` | `0.4.13` | (MIT OR Apache-2.0) AND NCSA |
| `memchr` | `2.8.3` | Unlicense OR MIT |
| `memoffset` | `0.9.1` | MIT |
| `nix` | `0.32.0` | MIT |
| `num-traits` | `0.2.19` | MIT OR Apache-2.0 |
| `once_cell_polyfill` | `1.70.2` | MIT OR Apache-2.0 |
| `oorandom` | `11.1.5` | MIT |
| `page_size` | `0.6.0` | MIT/Apache-2.0 |
| `poly1305` | `0.9.1` | Apache-2.0 OR MIT |
| `proc-macro2` | `1.0.107` | MIT OR Apache-2.0 |
| `proptest` | `1.12.0` | MIT OR Apache-2.0 |
| `quote` | `1.0.47` | MIT OR Apache-2.0 |
| `rand_core` | `0.10.1` | MIT OR Apache-2.0 |
| `rand_xorshift` | `0.5.0` | MIT OR Apache-2.0 |
| `rand` | `0.10.5` | MIT OR Apache-2.0 |
| `regex-automata` | `0.4.19` | MIT OR Apache-2.0 |
| `regex-syntax` | `0.8.12` | MIT OR Apache-2.0 |
| `regex` | `1.13.2` | MIT OR Apache-2.0 |
| `rustc_version` | `0.4.1` | MIT OR Apache-2.0 |
| `same-file` | `1.0.6` | Unlicense/MIT |
| `semver` | `1.0.28` | MIT OR Apache-2.0 |
| `serde_core` | `1.0.230` | MIT OR Apache-2.0 |
| `serde_derive` | `1.0.230` | MIT OR Apache-2.0 |
| `serde_json` | `1.0.157` | MIT OR Apache-2.0 |
| `serde_spanned` | `1.1.3` | MIT OR Apache-2.0 |
| `serde` | `1.0.230` | MIT OR Apache-2.0 |
| `sha2` | `0.11.3` | MIT OR Apache-2.0 |
| `shlex` | `2.0.1` | MIT OR Apache-2.0 |
| `snow` | `0.10.3` | Apache-2.0 OR MIT |
| `strsim` | `0.11.1` | MIT |
| `subtle` | `2.6.1` | BSD-3-Clause |
| `syn` | `2.0.119` | MIT OR Apache-2.0 |
| `syn` | `3.0.10` | MIT OR Apache-2.0 |
| `tinytemplate` | `1.2.1` | Apache-2.0 OR MIT |
| `toml_datetime` | `1.1.3+spec-1.1.0` | MIT OR Apache-2.0 |
| `toml_parser` | `1.1.7+spec-1.1.0` | MIT OR Apache-2.0 |
| `toml` | `1.2.3+spec-1.1.0` | MIT OR Apache-2.0 |
| `typenum` | `1.20.1` | MIT OR Apache-2.0 |
| `unarray` | `0.1.4` | MIT OR Apache-2.0 |
| `unicode-ident` | `1.0.27` | (MIT OR Apache-2.0) AND Unicode-3.0 |
| `universal-hash` | `0.6.1` | MIT OR Apache-2.0 |
| `utf8parse` | `0.2.2` | Apache-2.0 OR MIT |
| `walkdir` | `2.5.1` | Unlicense/MIT |
| `winapi-util` | `0.1.11` | Unlicense OR MIT |
| `winapi` | `0.3.9` | MIT/Apache-2.0 |
| `windows-link` | `0.2.1` | MIT OR Apache-2.0 |
| `windows-sys` | `0.61.2` | MIT OR Apache-2.0 |
| `winnow` | `1.0.5` | MIT |
| `zerocopy-derive` | `0.8.66` | BSD-2-Clause OR Apache-2.0 OR MIT |
| `zerocopy` | `0.8.66` | BSD-2-Clause OR Apache-2.0 OR MIT |
| `zeroize` | `1.9.2` | Apache-2.0 OR MIT |
| `zmij` | `1.0.23` | MIT |

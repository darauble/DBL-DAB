# Credits

- **ShellSDR's plugin SDK** (`shellsdr-plugin`, GPL-3.0-or-later): the C interface and its Rust
  side, from ShellSDR.
- **faad2** 2.11.2 (GPL-2.0-or-later), <https://github.com/knik0/faad2>: the HE-AAC v2 decoder for
  DAB+ audio, unchanged in `third_party/faad2` (see its PROVENANCE.md).
- **symphonia** (`symphonia-bundle-mp3`, `symphonia-core`, MPL-2.0),
  <https://github.com/pdeljanov/Symphonia>: the MPEG Layer II decoder for DAB audio.
- **RustFFT** (MIT / Apache-2.0), **num-complex** (MIT / Apache-2.0), **serde** and
  **serde_json** (MIT / Apache-2.0), **zune-jpeg** (MIT / Apache-2.0 / Zlib), **png** (MIT /
  Apache-2.0), **cc** (MIT / Apache-2.0).
- The standards: ETSI EN 300 401 (DAB), ETSI TS 102 563 (DAB+ audio), ETSI TS 102 980 (DL Plus),
  ETSI EN 301 234 and TS 101 499 (MOT and the slideshow), ETSI TS 101 756 (registered tables:
  character sets, programme types, countries, user applications).
- The EBU Latin character table is ShellSDR's (its RDS decoder).

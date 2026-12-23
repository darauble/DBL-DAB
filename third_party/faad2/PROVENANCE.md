# faad2: provenance

`third_party/faad2` is the part of FAAD2 2.11.2 that DBL-DAB builds: `libfaad/`, `include/` and upstream's `COPYING`, `AUTHORS`, `README` and `ChangeLog`, unchanged.

| | |
|---|---|
| Upstream | <https://github.com/knik0/faad2> |
| Version | `2.11.2` (tag `2.11.2`, commit `673a22a`, "release FAAD2 2.11.2") |
| Licence | GNU GPL version 2 or later (`COPYING`, `README`) |

Copied from DBL-DRM's copy. Compiled by `build.rs` into the plugin as stock faad2, without `DRM_SUPPORT` (DAB+ needs the standard parametric stereo, not DRM's). Left out: the `frontend` tool, the fuzzers, the docs and the Bazel and CMake files.

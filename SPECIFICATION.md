# DBL-DAB specification

What the plugin does and how, section by section, with the decisions taken. The user-facing
description is the [README](README.md).

## 1. Scope (0.1.0, 2026-12-11)

- A ShellSDR VFO type `DAB` (plugin interface 1.1, ShellSDR 0.6.13-b or newer): DAB and DAB+
  radio services of an ensemble in transmission mode I (2.048 MS/s; modes II–IV are no longer
  used anywhere).
- One service plays per VFO; another VFO on the same channel may play another service.
- Not done: SPI/EPG, Journaline, TPEG (listed as the service's extras, not decoded); MOT
  directory mode (the slideshow uses header mode); conditional access; a transmitter database
  for TII (the ids are shown, not placed on a map).

## 2. Layout

| File | Part |
|---|---|
| `src/prs.rs` | Mode I constants, the phase reference symbol (tables 23/24), the frequency interleaving map |
| `src/ofdm.rs` | Acquisition and tracking, FFT, differential demodulation into soft bits per frame |
| `src/coding.rs` | Convolutional code, puncturing vectors PI1–PI24 and PI_X, Viterbi, energy dispersal PRBS, CRC-16 |
| `src/fic.rs` | The FIC: 3 symbols → 12 FIBs (4 per CIF in mode I) with CRC |
| `src/fig.rs` | FIG parsing into the `Ensemble` model; tables (UEP, PTY, announcements, user applications) |
| `src/msc.rs` | A sub-channel: time de-interleaving, UEP/EEP depuncturing, Viterbi, energy dispersal |
| `src/mp2.rs` | DAB audio: MPEG-1/2 Layer II frames (symphonia), PAD at the frame's end |
| `src/rs.rs`, `src/dabplus.rs`, `src/aac.rs` | DAB+: superframes, firecode, RS(120,110), access units, faad2 |
| `src/pad.rs` | PAD: X-PAD (short and variable), DLS and DL Plus, MOT slideshow |
| `src/charset.rs` | EBU Latin, UCS-2, UTF-8, ISO 8859-1 |
| `src/receiver.rs` | The whole receiver, free of ShellSDR: IQ in, audio 48 kHz stereo, events, signal, TII |
| `src/plugin/` | The ShellSDR plugin: the type (`mod.rs`), the DSP half (`proc.rs`), the frames (`msg.rs`), the service and view (`service.rs`), slide pictures (`image.rs`) |
| `src/bin/dab-wav.rs` | The receiver on a recording, without ShellSDR |

## 3. OFDM (`ofdm.rs`)

- Mode I: TU 2048, guard 504, symbol 2552, null 2656, 76 symbols, frame 196 608 samples (96 ms),
  1536 carriers.
- **Acquisition:** over two frames' samples, the start of the null symbol is the minimum of the
  energy in a sliding window of its length; the fine frequency from the guard interval's
  correlation (±1 kHz); the whole-carrier offset (±40 carriers) from the phase reference's
  differential correlation with the received one.
- **Tracking, per frame:** fine timing from the peak of the channel impulse response (the phase
  reference divided by its known value, inverse FFT); a correction of more than 8 samples takes
  the frame again; the fine frequency from the guard interval, followed with gain 0.3. Three
  frames in a row whose null symbol is not quiet (its energy at least a quarter of the signal's)
  start the acquisition again.
- **SNR:** signal over null-symbol power.
- **Soft bits:** carrier k of symbol l times the conjugate of symbol l−1; real part for bit n,
  imaginary for bit 1536+n (n in de-interleaved order), scaled to i8 by the mean magnitude.

## 4. FIC and the ensemble (`fic.rs`, `fig.rs`)

- 3 symbols = 9216 soft bits, 4 blocks of 2304: PI16 ×21, PI15 ×3, the tail PI_X → 768 bits →
  Viterbi → energy dispersal → 3 FIBs of 30 bytes (CRC-16 CCITT, inverted).
- FIGs taken: 0/0 (EId, alarm flag, CIF count), 0/1 (sub-channels: UEP index or EEP A/B with
  level and size), 0/2 (services and components; a component is its sub-channel, or its SCId in
  packet mode), 0/3 (packet components), 0/5 (language), 0/6 (service links: RDS PI, DAB SId),
  0/8 (SCIdS), 0/9 (ECC, local time offset), 0/10 (UTC), 0/13 (user applications), 0/17 (PTY),
  0/18 (announcement support), 0/19 (announcements on now), 0/21 (other frequencies; a list
  whose length does not fit its kind is left out), 0/24 (other ensembles), 1/0, 1/1, 1/4, 1/5
  (labels and short labels).

## 5. A service's audio (`msc.rs`, `mp2.rs`, `dabplus.rs`)

- The CIF (18 symbols, 55 296 bits) holds 864 capacity units of 64 bits. A sub-channel's bits
  are time de-interleaved (16 frames, delays 0 8 4 12 2 10 6 14 1 9 5 13 3 11 7 15 by the bit's
  index mod 16), depunctured by its profile (UEP: table 8's 64 entries; EEP-A/B: the formulas
  of 6.2.2), decoded, de-dispersed: a logical frame of bitrate × 3 bytes.
- **DAB (ASCTy 0):** Layer II frames assembled across logical frames and decoded by symphonia;
  the PAD is at the frame's end, before the 2 or 4 bytes of scale-factor CRC.
- **DAB+ (ASCTy 63):** 5 logical frames are a superframe, RS(120,110) interleaved by
  bitrate/8 bytes; the firecode marks the first; the header gives the AAC parameters (32 or
  48 kHz core, SBR, PS) and the access units' starts, each with its CRC; faad2 decodes with the
  AudioSpecificConfig made from them (960-sample frames); PAD in the AUs' DSE.
- Out at 48 kHz stereo (linear interpolation from 32/24/16 kHz; mono as both sides).

## 6. PAD (`pad.rs`)

- F-PAD's type and the X-PAD indicator; short X-PAD (4 bytes) or variable with its contents
  indicator list; continuation for application types continued from the previous frame.
- DLS: segments with toggle, first/last, charset; reassembled and checked by CRC; the clear
  command; DL Plus tags (content type, start, length) on the label they refer to.
- MOT: data groups (application types 12/13 with the length indicator 1), segments by
  transport id, the header (ContentName, the type) and the body; a picture complete with all
  its segments is a slide.

## 7. TII (`receiver.rs`)

The null symbol of a transmitter in an SFN carries pairs of carriers: for sub id c (0–23) and
main id p (0–69), carrier pairs k = 384q + 48b + 2c (q 0–3) in the four of eight blocks b that
p's pattern sets (table of the 70 eight-bit values with four bits set, in rising order). The
null symbols' carrier power is averaged over 16 frames; a (p, c) is found when its four blocks
are each above 6 times the median and the fifth strongest a third of the fourth at most. Shown
as `pp-cc (dB)`.

**Unchecked against a known transmitter:** the recording finds `30-01` steadily at 27 dB, a
plausible id; the mapping of patterns to main ids follows the standard's table as read, and
needs one transmitter with a published id to confirm it.

## 8. The plugin

- **Type:** id `DAB`, token `dab`, native output audio (48 kHz stereo WAV), bandwidth 1.536 MHz,
  snap 16 kHz, mode label `DAB`, minimum baseband 2.048 MHz. Setting `service` (SId in hex,
  empty = the first service by name), kept in bookmarks.
- **Plan:** one channel of exactly 2.048 MS/s at the VFO; audio, stereo.
- **Proc:** the receiver on the channel; audio paced to the input (48 000 samples a second of
  input, silence while none is decoded; a backlog over 0.6 s is cut to 0.3 s); a gap or retune
  resets it. Data frames (JSON, `msg.rs`): the ensemble (when it changes, else every 5 s), the
  signal (every 0.5 s), labels, clears, TII; a slide is a frame of its own (id `slide <SId>
  <mime> <name>`, the picture's bytes).
- **Service and view:** as ShellSDR's FM RDS view: a status line (channel, ensemble, the
  service playing, codec, SNR, FIC), tabs Services, Now, Slide, Ensemble, Scan, Heard; F-keys
  `1Help 2Save 3View 4Scan 5Tune 6Copy 7Prev 8Next`; letters `s t c n p`; an F9 menu; the detail
  pane of the service playing; an announcement banner (alarm: red, bell, notification).
- **Records:** each radio service heard, at most once in 10 minutes per ensemble and service.
- **Scan:** Band III 5A–13F (not the N channels), each tuned with `post_effects`
  (`Tune` with `service` emptied) from the service's 1-second tick: on to the next after 3 s
  without sync, 10 s at most, or 4 s once the ensemble has a name; at the end the VFO goes back.
  Needs ABI 1.1 (refused with a notice on an older ShellSDR).

## 9. Tests

`cargo test`: unit tests of each part (the OFDM on a synthetic signal with a frequency offset,
codes, CRC, PRBS, UEP profiles filling their capacity, FIGs, PAD, RS, firecode, faad2's
configuration, TII ids, resampling, PNG slides); with the BBC recording in `tmp/dabplus/` (`dab_BBC_*.wav`, made by `dab-raw2wav`) the
ensemble's JSON round trip. ShellSDR's `tests/plugin_dab.rs` (ignored; `DAB_LIB`, `DAB_IQ`)
runs the plugin in the app on a recording and prints the tabs.

Measured on real recordings:

| Recording | Kind | Result |
|---|---|---|
| BBC National DAB, UK, 12B, 40 s, SNR 23 dB (WAV 16-bit) | DAB, MP2 | FIBs 100%, MP2 frames 1633 good of 1635, labels and audio of every service; 8.4% of one core |
| Bayern, Germany, 11D, 26 s, SNR 12 dB (rtl_sdr u8) | DAB+ HE-AAC 80 kbit/s | AUs 624 of 624 good, DL Plus (title, artist), a JPEG slide; through ShellSDR: the slide tab and its PNG |
| Sydney 9A, Australia, 73 s, SNR 18 dB (rtl_sdr u8) | DAB+ HE-AAC v2 32 kbit/s, HE-AAC 64 kbit/s | AUs 1803 of 1803 and 1815 of 1815 good, PNG and JPEG slides |

The DAB+ recordings are from the DAB-Radio project's `raw-iq-data` release
(github.com/williamyang98/DAB-Radio).

# DBL-DAB: DAB and DAB+ digital radio for ShellSDR

A [ShellSDR](https://github.com/darauble/ShellSDR) plugin that adds a **DAB** VFO type: tune a VFO to a Band III
channel (174–240 MHz) and it plays the ensemble's radio services in stereo, shows what each
one says about itself, its slideshow pictures and the transmitters it hears, and can scan
Band III for ensembles. It also includes `dab-wav`, which decodes a baseband recording without
ShellSDR, and `dab-raw2wav`, which makes other programs' DAB recordings playable in ShellSDR.

- **DAB** (MPEG-1/2 Layer II audio) and **DAB+** (HE-AAC v2 with Reed-Solomon outer code).
- Transmission mode I (the only mode in use), 2.048 MS/s, any SDR that ShellSDR can run at
  2.048 MS/s or more.
- Pure Rust, apart from faad2 (C, built in) for DAB+ audio.

Status: 0.1.0, first release. Tested on real recordings: DAB (MP2) on the BBC National DAB
ensemble (UK, 12B), DAB+ on Bayern (Germany, 11D: HE-AAC, DL Plus, slideshow) and Sydney 9A
(Australia: HE-AAC v2, about 50 services, slideshow), with no bad audio frames. Not yet tried on a
live SDR; reports are welcome.

**NOTE:** This is a separate plugin, not a part of ShellSDR itself. ShellSDR loads it automatically
when its library is in one of ShellSDR's
[plugin folders](https://github.com/darauble/ShellSDR#vfo-type-plugins), and the DAB type then
appears in the VFO's type list. Every ShellSDR release also carries this plugin's latest packages,
so ShellSDR and DAB can be downloaded from the same page.

## Installing

Needs ShellSDR `0.6.13-b` or newer (plugin interface 1.1: stereo, and the scan).

The packages are on this project's [releases page](https://github.com/darauble/DBL-DAB/releases),
and the latest of them also on [ShellSDR's](https://github.com/darauble/ShellSDR/releases), beside
ShellSDR's own:

| Package | Architecture | System |
|---|---|---|
| `dbl-dab_<version>-1_amd64.deb`, `dbl-dab-<version>-x64.tar.gz` | x86_64 | Ubuntu 24.04 and newer, Debian 13 |
| `dbl-dab_<version>-1_arm64.deb`, `dbl-dab-<version>-arm64.tar.gz` | aarch64 | Debian 13 / Raspberry Pi OS 13 64-bit (Pi 3, 4, 5, Zero 2 W), Ubuntu 26.04 |
| `dbl-dab-<version>-win64.zip` | x86_64 | Windows 10 / 11: `plugins\dbl_dab.dll` and its licences in `plugins\dbl-dab\`, for when the full ShellSDR runs on Windows (only its network client does now) |

**Debian package** (with ShellSDR's `.deb`, or after it):

```sh
sudo apt install ./dbl-dab_0.1.0-1_amd64.deb      # /usr/lib/shellsdr/plugins/libdbl_dab.so, /usr/bin/dab-wav, dab-raw2wav
shellsdr --plugins                                 # DAB 0.1.0 by DBL-DAB: loaded
```

`sudo apt remove dbl-dab` removes it again.

**Tarball**, for yourself or for everyone:

```sh
tar -C ~/.local -xzf dbl-dab-0.1.0-x64.tar.gz           # ~/.local/lib/shellsdr/plugins/, ~/.local/bin/
sudo tar -C /usr/local -xzf dbl-dab-0.1.0-x64.tar.gz    # /usr/local/lib/shellsdr/plugins/, /usr/local/bin/
shellsdr --plugins                                       # lists DAB 0.1.0
```

It holds `lib/shellsdr/plugins/libdbl_dab.so`, `bin/dab-wav`, `bin/dab-raw2wav` and the licences in
`share/doc/dbl-dab/`; to uninstall, remove those three files and that folder. Install it in one place only: a second copy is refused ("type id DAB is
taken"), and `shellsdr --plugins` shows which one is loaded.

**From source** (Rust 1.88 or newer and a C compiler, with ShellSDR's source beside this folder for
the plugin SDK, `../ShellSDR/plugin-sdk`):

```sh
cargo build --release
cp target/release/libdbl_dab.so ~/.local/lib/shellsdr/plugins/
```

### Building the packages

`tools/dev` builds in a container (Docker only on the host; Ubuntu 24.04 for x86_64, Debian 13
for arm64, MinGW for the Windows DLL), so the library links against the oldest glibc it has to run
with (2.35). The SDK comes from `$SDK_DIR` (default `../ShellSDR/plugin-sdk`).

```sh
tools/dev build release x64      # -> dist/dbl-dab-<version>-x64.tar.gz   (also arm64, win64, all)
tools/dev deb arm64              # -> dist/dbl-dab_<version>-1_arm64.deb  (also x64, all)
```

A beta `0.1.1-b` is the Debian version `0.1.1~b-1`, so the release sorts after it.

**Releases:** the GitHub workflow (`.github/workflows/build.yml`) builds the same packages on every
push, with the SDK from ShellSDR's `master`, and installs the x86_64 `.deb` on Ubuntu 24.04, 26.04
and Debian 13. A tag `release/vX.Y.Z` (it must match `Cargo.toml`'s version) makes the GitHub
release with all the packages. ShellSDR's next release takes the `.tar.gz` and `.deb` files of the
latest one, checks that the plugin loads and attaches them (ShellSDR's `plugins.list`).

## Using it

Set a VFO's type to **DAB** and tune it to a channel's center (12B is 225.648 MHz; the VFO
snaps to 16 kHz). The VFO's setting **Service (SId)** says which service plays: empty plays the
first, and a bookmark keeps it, so a bookmark is one station. `o` on the VFO block (or the VFO
tab of the Work Area) opens its view:

| Tab | What it shows |
|---|---|
| **Services** | The ensemble's radio services: name, SId, DAB or DAB+, bit rate, protection, programme type, extras (slideshow, EPG, journaline...), the FM station it is also on (RDS PI). ▶ marks the one playing; Enter plays another. |
| **Now** | The service's log, as the FM RDS log: a heading (service, channel, ensemble, SId, type, FM PI), then every change of its text label with the time, and the song (`## time Artist — Title`) when the service tags it (DL Plus). F2 saves it as Markdown. |
| **Slide** | The last slideshow picture (JPEG or PNG), in the terminal as half blocks and in the graphical window as a picture; each is saved as a PNG in ShellSDR's pictures folder. |
| **Ensemble** | Its name and id, the channel, the broadcast clock and local time offset, the country, the signal (SNR, frequency offset, FIC quality), the audio decoding, the transmitters heard (TII), the sub-channels and who uses them, data services, announcements, other frequencies, services also in other ensembles. |
| **Scan** | Ensembles the Band III scan found: channel, MHz, name, EId, services, SNR, TII. Enter tunes there. |
| **Heard** | A record of every radio service heard (at most once in 10 minutes each): channel, ensemble, service, SId, type, bit rate, programme type, SNR. ShellSDR keeps them in day files (`dab/YYYY-MM-DD.ndjson` in the recordings folder), lists, searches and filters them like its own decoders' messages. |

Keys (also on the function-key bar and in the F9 menu):

| Key | |
|---|---|
| F1 | Help |
| F2 | Save the service's log (Markdown) |
| F3 or `t` | Next tab |
| F4 or `s` | Scan Band III (5A–13F); again stops. The VFO visits each channel, waits for an ensemble's name (at most 10 s, 3 s without a signal) and goes back where it was at the end. |
| F5 or Enter | Play the service selected (Services) or tune to the ensemble (Scan) |
| F6 or `c` | Copy the song (artist and title) or the label |
| F7 / F8, `p` / `n` | Previous / next service of the ensemble |

An **alarm announcement** (EN 300 401's "Alarm", used for emergency warnings) puts a red banner
at the top, rings the bell and sends a desktop notification; other announcements (traffic,
news...) show in a plain banner while they last.

The VFO's native recording is the audio, a 48 kHz stereo WAV.

## Screenshots

The main Services tab:

![Services](screenshots/DBL-DAB-Services.png)

The Now tab with the playlist:

![Now](screenshots/DBL-DAB-Playlist.png)

Displaying and saving pictures sent in the DAB+ stream:

![Slide](screenshots/DBL-DAB-Slides.png)

Of course, these examples are from the graphical window (`shellsdr --gui`, egui). In a real terminal
(ShellSDR's main purpose) the pictures are drawn in half blocks:

![Slide in the terminal](screenshots/DBL-DAB-Slides-TUI.png)

The Ensemble tab:

![Ensemble](screenshots/DBL-DAB-Ensemble.png)

"Iron" theme was used for these examples.

## What is "hidden" in DAB

DAB sends far more than audio. An ensemble is a 1.5 MHz block that carries 10–20 services at
once, and around them a *Fast Information Channel* (FIC) that describes everything. This is what
it may carry, and what the plugin shows:

- **The ensemble's map** (FIC, FIGs 0/0–0/2, 1/0, 1/1): its name and id, every service, its
  sub-channels with bit rate and error protection. → Services, Ensemble.
- **Dynamic label (DLS)**: a line of text, like RDS RadioText but up to 128 characters: now
  playing, presenter, phone-in number. → Now.
- **DL Plus**: tags inside the label saying which part is the artist, the title, the programme,
  a phone number, a web address... the radio equivalent of song metadata. → Now (`## Artist —
  Title`), Copy.
- **Slideshow (MOT SLS)**: pictures (JPEG or PNG, usually 320×240): album covers, the
  presenter, adverts, news headlines, weather maps. → Slide.
- **Programme type (PTY)**: News, Rock, Classical... as RDS, sometimes per programme. → Services.
- **Announcements** (FIG 0/18, 0/19): a service may break in for traffic, news, weather, a
  warning, an **alarm**. Radios switch to it automatically. → banner.
- **Links to FM and other ensembles** (FIG 0/6, 0/21, 0/24): the RDS PI of the same station on
  FM, other frequencies (FM, AM, DRM, other DAB channels), and which other ensembles also carry
  a service: how a car radio follows a station across the country. → Services, Ensemble.
- **Transmitter identification (TII)**: a pattern of carriers in the null symbol identifying
  each transmitter of a single-frequency network (several transmitters on one channel); with a
  list of transmitters (e.g. FMList, or the UK's Ofcom data) it tells which mast you hear, and
  how far. → Ensemble, Scan, Heard.
- **Time and date** (FIG 0/10) with the local time offset and the **country** (ECC, FIG 0/9).
  → Ensemble.
- **Electronic Programme Guide (SPI/EPG)**: schedules of the coming days (the BBC sends it as
  the "BBC Guide" data service). Shown as a data service; not decoded yet.
- **Journaline**: a teletext-like news service in text pages. Listed as an extra; not decoded.
- **TPEG / TTI**: traffic and travel information for navigation devices. Listed; not decoded.
- **Data services**: packet-mode data (EPG, software updates for receivers, sometimes paging).

## dab-wav

```sh
dab-wav <baseband.wav> [SId (hex)] [audio.wav]
```

Decodes a 2.048 MS/s I/Q recording: a WAV (ShellSDR's or SDR++'s baseband recording; 8, 16-bit or
float) or rtl_sdr's raw unsigned 8-bit file (welle.io's and DAB-Radio's `.raw`; the center is read
from `fHz<n>` in the name if there). With an audio file, the slides are written beside it:
prints the labels, slides and transmitters as they come, then the ensemble with every service
and component, the signal and the audio decoding; writes the service's audio to a 48 kHz stereo
WAV.

## dab-raw2wav

```sh
dab-raw2wav <in.raw | in.wav> [--center <Hz | MHz | channel>] [out.wav]
```

Makes a recording playable in ShellSDR (Source: File): 16-bit I/Q with the center frequency and
`rec_type=baseband` in its comment, named `…_<center>Hz.wav`. It takes rtl_sdr's raw 8-bit
files (welle.io, DAB-Radio) and WAVs whose center ShellSDR does not see (SDR#'s `auxi` chunk).
The center comes from `--center` (`12B`, `225.648`, `225648000`), else `fHz<n>` or a channel's
name in the file name, else the `auxi` chunk.

## How it works

The signal path (EN 300 401): OFDM (2048-point FFT, the null symbol for timing, the phase
reference for fine timing and frequency, 1536 carriers, differential QPSK) → frequency
de-interleaving → the FIC (3 symbols: depuncturing, Viterbi, energy dispersal, FIBs with CRC)
→ the ensemble → the service's sub-channel in the MSC (time de-interleaving over 16 frames,
depuncturing with EEP or UEP profiles, Viterbi, energy dispersal) → MP2 frames (symphonia) or
DAB+ superframes (firecode, Reed-Solomon RS(120,110), access units, faad2) → audio and PAD (the
label, DL Plus, MOT slideshow). The details are in [SPECIFICATION.md](SPECIFICATION.md).

About 8% of one core of a current x86 CPU for a 128 kbit/s service.

## Licence

GPL-3.0-or-later (see [LICENSE](LICENSE)); it uses ShellSDR's plugin SDK (GPL-3.0-or-later),
faad2 (GPL-2.0-or-later, in `third_party/faad2`) and symphonia's MP2 decoder (MPL-2.0). Credits
in [CREDITS.md](CREDITS.md).

Every package carries the licences in `share/doc/dbl-dab/` (the `.deb`: `/usr/share/doc/dbl-dab/`,
with `NOTICE` as its `copyright`; the Windows zip: `plugins\dbl-dab\`):
[`NOTICE`](assets/licenses/NOTICE) (what is in the files, whose it is, where the source is), `GPL-3`,
`GPL-2` (faad2's), [`THIRD-PARTY.md`](assets/licenses/THIRD-PARTY.md) (every Rust crate compiled in,
with its version, source, licence texts and copyright notices) and `CREDITS.md`; the Windows zip
also MinGW-w64's runtime notices. `tools/third-party` writes `THIRD-PARTY.md` from `Cargo.lock`
(run it after changing a dependency; the workflow fails while it is out of date).

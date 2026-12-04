# RP Morse

[Try the live simulator](https://aughey.github.io/rp-morse/) · [Build and deployment status](https://github.com/aughey/rp-morse/actions/workflows/pages.yml)

Rust and Embassy iambic keyer firmware for the [Waveshare RP2040-Touch-LCD-1.28](https://www.waveshare.com/rp2040-touch-lcd-1.28.htm) (Amazon ASIN B0C4PM196G), with its circular 240 × 240 GC9A01A display. It starts at 20 WPM in Iambic B, with radio keying and USB typing disabled. The round-screen layout shows speed, both sets of paddle contacts, the current element pattern, decoded text, and memory status. The offline browser simulator uses the same renderer. The CST816S touch controller drives perimeter menus on both the board and browser simulator.

The async controller owns the key line and timestamps the Morse elements. The screen consumes snapshots and updates changed rows using SPI DMA. USB runs the serial control port and HID keyboard alongside the keyer. Four 48-character message slots are stored in two reserved sectors at the end of the first 2 MiB of flash, alternating slots for each verified write.

## Touch controls

Tap anywhere in a button’s angular slice in the outer ring of the display. The center is reserved for status. Each contact performs one action; lift your finger before tapping again.

- **SPEED**: adjust 5–60 WPM with ±1, ±5, or the 20 WPM preset. Release paddles and wait for sending to finish before changing speed or mode.
- **OPERATE**: open from HOME for direct M1, M2, and M3 playback, +3/−3 character WPM (clamped to 5–60), TX, and STOP. These use the first three saved slots; the fourth remains available in MEMORY. Speed changes require an idle keyer.
- **Farnsworth**: SPEED → SPACING adjusts effective WPM independently from character WPM. MATCH restores normal spacing. Marks and gaps within characters use character speed; letter/word gaps use [ARRL PARIS Farnsworth timing](https://www.arrl.org/files/file/Technology/x9004008.pdf). Spacing is 5 WPM up to character speed. Lowering character speed clamps spacing; when both speeds match they change together. Physical paddles retain normal iambic timing.
- **MEMORY**: NEXT/PREV selects one of four slots; EDIT opens the selected message. Choose a group, then a character. MORE switches to the remaining letters, digits, space, and punctuation. DELETE removes the last character. SAVE stores up to 48 characters in flash; CANCEL discards changes. Delete all characters and save to erase a slot. Editing and saving require TX off and an idle keyer.
- **PLAY** sends the saved memory at the selected speed. With TX off it is practice playback; arm TX to key the radio interface. A paddle interrupts playback. **STOP** cancels sending and disarms TX.
- **SETUP**: choose Iambic A/B, toggle USB keyboard typing (HID), arm/disarm TX, or clear decoded text. TX and HID also have shortcuts on the home screen. HOME returns to the main display.

The memory screen shows the slot, TX state, and playback state. The editor shows the character count. The browser display accepts mouse or touch input and saves edited memories in browser storage; its TX/HID indicators model configuration without driving hardware or typing into other applications.

## Low-power standby and paddle wake

The board enters RP2040 dormant mode after **five minutes without activity**.
Paddles, sending, memory-button input, touch contact, and USB serial input restart
the idle interval. Standby waits for sending and decoding to finish and for all
contacts to be released. The browser simulator does not enter hardware standby.

Before stopping the clocks, the firmware disarms TX and HID, drives GP26 low,
switches off the GP25 backlight, sends LCD display-off/sleep commands, holds the
touch controller in reset, stops audio PIO/DMA, and disconnects USB. Each peripheral
task acknowledges that it has stopped; a three-second preparation timeout aborts
standby and resumes the tasks. Input during preparation also cancels standby.

Close **either paddle contact (GP16 or GP17 to GND)** to wake. The wake press is
consumed: both paddles must remain released for 20 ms before keying resumes.
TX and HID remain off until explicitly enabled again. The display is initialized
and redrawn, audio restarts silently, and USB enumerates again; reopen the serial
port if your terminal does not reconnect automatically. Touch, USB, and the optional
memory button do not wake a dormant board. RAM settings, unsaved editor text, and
saved memories are retained. The watchdog is stopped only while clocks are dormant.

This is standby with power still applied, not a battery disconnect. Board regulators
and the externally powered Audio Pack still consume current. The Audio Pack's MUTE
pin is not controlled by this firmware; reducing its standby consumption further
requires hardware changes. Measure current on the assembled device to establish
battery life. The timeout is `IDLE_TIMEOUT` in `src/standby.rs`.

Bench-check with the radio disconnected: leave the board idle for five minutes and
verify a dark backlight, stopped I2S clocks, USB disconnect, and GP26 low. Wake with
each paddle separately, then both together. Hold the waking contact and verify no
tone or key output until release and a new press. Verify USB reconnects, TX/HID stay
off, and memory/settings survive several sleep/wake cycles. Check that sending,
held contacts, touch, and serial input postpone standby. Firmware builds and host
tests do not verify physical wake, peripheral recovery, or standby current.

## Pin assignments

GPIO numbers below are RP2040 GPIO numbers for the RP2040-Touch-LCD-1.28. The display wiring follows [Waveshare's touch-board demo](https://github.com/waveshareteam/RP2040-Touch-LCD-1.28). Check connector continuity before connecting external paddles or radio interfaces.

| Function | GPIO | Wiring |
| --- | --- | --- |
| Paddle dit and dah | GP16, GP17 | Normally open contacts to board GND. Internal pull-ups are enabled. |
| Radio key output | GP26 | Active-high control **into a separate keying interface**. |
| Optional memory button (audio disabled build only) | GP27 | Momentary contact to board GND. Tap to play or cancel. Hold for 600 ms and release to select the next slot. Default audio firmware uses this pin as BCK instead. |
| LCD via SPI1 | GP8 DC, GP9 CS, GP10 SCK, GP11 MOSI, GP13 reset | Onboard GC9A01A, 16 MHz SPI. GP12 is LCD MISO, held as an input; the firmware only writes to the LCD. |
| Touch via I2C1 | GP6 SDA, GP7 SCL, GP22 reset | Onboard CST816S at address 0x15. GP21 interrupt is unused; coordinates are polled asynchronously. |
| LCD backlight | GP25 | Enabled automatically. No build feature is needed. |

This build targets the touch Waveshare board. Its GP13 reset wiring differs from the non-touch RP2040-LCD-1.28's GP12 reset. A non-touch factory demo is not a valid display test for this board.

### Numbered cable connector (P2)

The supplied cable is an **SH1.0 12-pin** cable. The numbers below are the board's
**P2 contact numbers**, verified against the GPIO_OUT block in
[Waveshare's schematic](https://files.waveshare.com/upload/3/3c/RP2040-Touch-LCD-1.28.pdf).
These are connector contacts, not RP2040 package-pin numbers. A view from the
cable's wire-entry side is mirrored relative to its mating face: identify pin 1
from the board/manufacturer pinout and check continuity to board ground before
numbering the loose wires. Do not infer pin 1 from a wire color.

| Cable pin | Board signal | Morse app connection |
| --- | --- | --- |
| 1 | GND | Paddle/button common ground; either ground contact can be used. |
| 2 | VSYS | Board power rail. Leave disconnected for USB-powered use. |
| 3 | RUN | RP2040 hardware reset, active low. Leave disconnected. |
| 4 | BOOT / QSPI_SS_N | Boot control, not a general-purpose input. Leave disconnected. |
| 5 | GND | Additional ground contact. |
| 6 | ADC_AVDD | ADC analog supply/reference rail. Leave disconnected. |
| 7 | GP16 | Dit contact; normally open switch to pin 1 or 5. |
| 8 | GP17 | Dah contact; normally open switch to pin 1 or 5. |
| 9 | GP18 | I2S DATA to Audio Pack header contact 12 (GP9). |
| 10 | GP26 | Active-high radio keying-interface control. |
| 11 | GP27 | I2S BCK to Audio Pack header contact 14 (GP10). Optional memory button only with audio disabled. |
| 12 | GP28 | I2S LRCK to Audio Pack header contact 15 (GP11). |

**Cable colors:** Waveshare's electrical schematic does not define a wire-color
assignment. Colors on the actual supplied harness have not been verified, so no
color-to-pin mapping is assumed here. Label each lead with its P2 number after a
continuity check. For example, label the verified GP16 lead **7 / DIT** and GP17
lead **8 / DAH**, whatever their colors.

The display is wired internally; none of the 12 cable leads need to be connected
for the screen or USB serial to work. GPIO inputs use 3.3 V logic.

For the IC-718, use a normally open isolated switch or isolated solid-state keying interface that closes the same two contacts as a straight key. Use a 10 kΩ pull-down at the interface's GP26 control input so it stays open while the Pico boots or resets. Keep the radio key jack electrically separate from the Pico GPIO. On the radio, use the rear ¼-inch KEY jack and set `CW PADDL` to `oF` for a straight key. Check the connector drawing in the [IC-718 advanced manual](https://www.icomeurope.com/wp-content/uploads/2025/02/IC-718_ENG_AM_0.pdf). Verify the interface opens at reset and during practice, then verify key pulses with a meter or scope before connecting the radio.

## Pico Audio Pack: 600 Hz hardware sidetone

The default firmware drives the [Pimoroni Pico Audio Pack (PIM544)](https://shop.pimoroni.com/products/pico-audio-pack).
It plays a 600 Hz sine in both channels during each Morse mark, including
physical/USB paddles and memory playback, with TX either on or off. It starts
silent. There is no separate audio enable command. Radio keying still uses GP26.

### Wiring to the Waveshare cable

Power off before wiring. Connect the Audio Pack with individual jumper wires;
its normal GP9/GP10/GP11 assignment conflicts with this board's LCD. The GPIO
labels at the Audio Pack end describe its **Pico-format socket contacts**, not
the GPIO numbers used by this firmware. The following wiring uses only the
Waveshare P2 cable, with contact numbering as described above:

- **P2 pin 9 / GP18 -> Audio Pack contact 12 / GP9 / I2S_DATA.**
- **P2 pin 11 / GP27 -> Audio Pack contact 14 / GP10 / I2S_BCK.**
- **P2 pin 12 / GP28 -> Audio Pack contact 15 / GP11 / I2S_LRCK.**
- **P2 pin 1 or 5 / GND -> Audio Pack contact 38 / GND.** Other Audio Pack
  contacts marked GND are equivalent.
- **P2 pin 2 / VSYS -> Audio Pack contact 39 / VSYS.** This powers the Pack's
  onboard 3.3 V regulator and headphone amplifier. For the initial test, power
  the Waveshare from USB and disconnect any battery. Do not add a second power
  source at the Audio Pack. For other power arrangements, check the available
  VSYS voltage and supply capacity against the Pack schematic first.
- **Audio Pack contact 29 / GP22 / MUTE: leave unconnected.** Its onboard 10 kOhm
  pull-up enables the DAC and headphone amp. Pulling this contact to GND mutes
  both outputs. Do not connect it to Waveshare GP22 (the touch reset).

These are two different connector numbering systems: P2 is the Waveshare
12-contact cable; Audio Pack contacts use the standard Pico 40-contact layout.
Use [Pimoroni's top/bottom pinout](https://cdn.shopify.com/s/files/1/0174/1800/files/pico-audio-pinout_600x600.png?v=1611503787)
to identify the socket orientation and check against the
[Audio Pack schematic](https://cdn.shopify.com/s/files/1/0174/1800/files/pico_audio_pack_schematic.pdf?v=1647429199).
Connect only the five required wires above; leave the other Pack contacts,
including 3V3, VBUS and MUTE, disconnected. No I2C configuration or MCLK wire
is needed: the DAC is strapped for I2S and derives its clock from BCK.

**Remove the optional GP27 memory button before using this build.** GP27 is
now a driven clock output; a button to GND would short it when pressed. Use the
touchscreen MEMORY/PLAY controls or USB instead. To restore the original button
and leave GP18/GP28 unused, disconnect the audio signal wires and build with:

```powershell
cargo +stable firmware --no-default-features
```

### Driver and signal details

`src/audio.rs` contains the eight-instruction PIO program and async DMA driver.
It uses PIO0 state machine 0 and DMA channel 1; the display retains DMA channel 0.
GP27 and GP28 must remain consecutive because BCK and LRCK are PIO side-set pins.
The program shifts MSB first, changes DATA on BCK's falling edge, and changes
LRCK one bit before the next channel's MSB, as required by standard I2S.

The stream is signed 16-bit stereo at nominally 48 kHz: LRCK is 48 kHz, BCK is
1.536 MHz, and the PIO instruction clock is 3.072 MHz. The divider is calculated
from the actual system clock; its fractional rounding slightly changes the
sample rate and pitch. Each 32-bit DMA word holds the left sample in the upper
half and the identical right sample in the lower half. `src/sidetone.rs` generates
the 80-sample sine with integer math, a full-scale peak of 32767 (0 dBFS), and a 3 ms
attack/release ramp to reduce key clicks.

Two 96-frame buffers overlap synthesis and DMA. Audio runs on its own SWI_IRQ_0
interrupt executor so display rendering cannot block normal refills. It keeps
streaming zeros between marks, allowing the DAC to retain clock lock. Buffering
adds up to about 4.2 ms before a new envelope starts, plus the 3 ms ramp and the
DAC's own delay. Flash saves are allowed only while idle; flash operations or
other long interrupt-masking sections can interrupt the stream temporarily.
Do not use this audio output as the radio keying signal.

### Build and bench check

Build/load using the normal instructions below; `pico-audio` is enabled by
default. Firmware volume is full scale. Start with the headphone gain switch on
**LOW**. Use the **PHONES** jack for headphones, or **LINE OUT** for powered
speakers/an external amplifier. Neither output is a bare-speaker power output.

With TX off, send `dit` and `dah` over USB: each should produce a short/long tone
and then silence. Check both physical paddles, memory PLAY, STOP, and paddle
interruption of playback. These checks do not need a radio connected. On a
logic analyzer, check GP27 for approximately 1.536 MHz and GP28 for approximately
48 kHz; decode GP18 as standard 16-bit I2S with a one-bit delay. Confirm identical
left/right samples and zeros after the release ramp. Compilation and host tests
verify software behavior; physical output/timing still require this bench test.

## Browser preview

Run the keyer without a board. This builds Rust to WebAssembly. The browser and firmware share the Morse engine, decoder,
message playback, and embedded-graphics display renderer.

One-time setup:

```powershell
rustup target add wasm32-unknown-unknown --toolchain stable
cargo +stable install trunk --locked
```

From the repository root:

```powershell
.\preview.ps1
```

This builds the simulator, starts a local server, opens
[the preview](http://127.0.0.1:8090), and rebuilds when source files change.
Use `-Port 8091` to choose another port, or `-NoOpen` to skip opening a browser.
Stop the server with Ctrl+C. You can also run Trunk directly:

```powershell
$env:RUSTUP_TOOLCHAIN = 'stable'
trunk serve --config web/Trunk.toml --open
```

Hold the on-screen paddles or the left/right arrow keys (outside input fields).
Hold both to squeeze; change between Iambic A/B and 5–60 WPM. Four message slots
are saved in browser storage; press Save before Play. Enable the optional 600 Hz
sidetone to hear the keyer. Stop or Escape cancels activity. The display is the
same 240 × 240 pixel renderer as the device. This is a practice simulator;
GPIO, flash hardware, USB serial, and HID are not emulated.

For a static release build, run `.\preview.ps1 -Build -Release`. Serve the files
in `target/web-dist/` with an HTTP server; opening `index.html` as a local file
does not load WebAssembly correctly.

To run the built simulator offline, use `.\offline.ps1`. It serves the bundled
HTML, JavaScript, and WebAssembly at [the offline simulator](http://127.0.0.1:8092)
using PowerShell and .NET; Rust, Trunk, and Internet access are not needed at run
time. Keep that PowerShell window open. The distributable `rp-morse-offline.zip`
contains the launcher, prebuilt site, and board firmware. Extract it and run
`offline.ps1` from the extracted folder.

## Build and load

With a current stable Rust toolchain and `elf2uf2-rs` installed:

```powershell
rustup target add thumbv6m-none-eabi --toolchain stable
cargo +stable firmware
elf2uf2-rs .\target\thumbv6m-none-eabi\release\rp-morse .\target\rp-morse.uf2
Get-Content D:\INFO_UF2.TXT
Copy-Item -LiteralPath .\target\rp-morse.uf2 -Destination D:\rp-morse.uf2
```

The default build uses the RP2040-Touch-LCD-1.28 pinout, including GP25 backlight. Verify that the selected drive is the RP2040 BOOTSEL volume before copying the UF2. When the device reboots, Windows should show a USB serial port and a USB keyboard.

## Test and operate

Open the serial port in a terminal that sends complete lines, such as a serial monitor with local echo and CR or LF. Speed is immaterial over USB CDC. Send `help` for commands.

| Command | Action |
| --- | --- |
| `status` | Show speed, iambic mode, radio and keyboard settings, and selected memory. |
| `spacing 10` | Set effective Farnsworth playback speed, no higher than character speed. |
| `speed 25` or `mode a` | Change speed from 5–60 WPM or choose Iambic A/B. |
| `dit`, `dah`, `squeeze 120`, `release` | Exercise either virtual contact or both. Pass a hold duration from 1–3000 ms. Virtual paddles are available with TX off. |
| `store 1 CQ CQ DE N9IOX` | Save an uppercase Morse message. Send `store 1` with no message to erase it. Edit memories with TX off. |
| `memory 1`, `play 1`, `stop` | View or play a slot. A paddle press interrupts playback. `stop` cancels activity and disarms TX. |
| `hid on`, `hid off` | Enable or disable decoded keystrokes. Test with a text field focused and a US keyboard layout. |
| `tx on`, `tx off` | Arm or disarm GP26. Arm with the paddles released. |
| `clear` | Clear the decoded text and pending pattern. |

For a bench check, use `dit` and wait for **E**. Use `dah` and wait for **T**. With a paddle plugged in, check that **PADDLE** shows the correct contact for each lever. Set Iambic A and send `squeeze 30` at 20 WPM for **E**, then repeat in Iambic B for **A**. To check HID, send `hid on`, focus the test application during a long memory playback, and verify the received text. USB keystrokes go to the active application and include characters from both paddles and memory playback.

Use `cargo +stable test --workspace` for the core and browser adapter tests.

## GitHub Pages and CI

The public simulator is deployed to <https://aughey.github.io/rp-morse/> by
`.github/workflows/pages.yml`. Every push to `main` checks Rust formatting, runs
the workspace tests, builds the RP2040 firmware and browser simulator, and
publishes the site using GitHub Pages. Pull requests run the same checks and
produce a downloadable simulator artifact without deploying. The workflow can
also be started manually from Actions. Trunk is pinned to 0.22.2 and its downloaded
binary is verified against the release checksum.

The production build uses `/rp-morse/` as its public URL so the JavaScript and
WebAssembly load correctly from the project site. Repository Settings → Pages
must use **GitHub Actions** as its publishing source. The deployment uses the
workflow token; no personal access token needs to be stored in repository secrets.

For a blank display, `display` reports the diagnostic firmware version, uptime,
initialization stage, completed rows and bytes, DMA timeouts, and configured pins.
Panel register readback is not implemented; GP12 is an unused MISO input and GP13 drives reset. `display test` leaves red,
green, and blue bands on the panel. Compare with `display test blocking` to bypass
DMA, or use `display speed 1000000` to lower the SPI clock. `display redraw`
restores the keyer screen; `display reset` repeats initialization. These diagnostic
actions stop playback and disarm TX. `bootloader` disarms TX and reboots into
BOOTSEL for the next UF2 copy.

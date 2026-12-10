# Crazyflie bootloader

This module provides access to the Crazyflie bootloader as well as the deck flashing
subsystem. It supports the following commands:

```text
Usage: cfcli bootload <COMMAND>

Commands:
  info      Print bootloader information
  releases  List available releases
  targets   List of hardcoded targets
  flash     Flash firmware to the device
  help      Print this message or the help of the given subcommand(s)
```

## Show bootloader information

This command shows you the bootloader version and other related information of the connected Crazyflie.

```text
cfcli bootload info
```

To flash, or show the bootloaders of, every Crazyflie of a swarm, see
[Swarms](swarm.md#flashing).

## List available releases

This command will list the available releases from the [Crazyflie release repository](https://github.com/bitcraze/crazyflie-release).

```text
cfcli bootload releases
```

## Flash firmware

Using the flash command you can flash releases, local ZIP files and BIN files. It's also possible
to combine the commands, where BIN files will take precidence over files in the release or ZIP files.

```text
Flash firmware to the device

Usage: cfcli bootload flash [OPTIONS] <--release [<RELEASE>]|--zip <ZIP>|--bin <BIN>>

Options:
      --release [<RELEASE>]
          Release name, interactive selection if left blank (cannot be combined with zip)

      --zip <ZIP>
          Release ZIP file path (cannot be combined with release)

      --bin <BIN>
          Comma-separated list of key=value pairs for targets and binary files.
          Note that these will override any files in release or zip.
          Optionally append @address or @page to the target to override the
          flash start location. Use 0x prefix for addresses, bare numbers for pages.

          Example: stm32-fw=cf2_stm.bin,nrf51-fw=cf2_nrf.bin
          Example: stm32-fw@0x08004000=custom.bin (flash at address 0x08004000)
          Example: stm32-fw@16=custom.bin (flash at page 16)

      --targets [<TARGETS>]
          Comma-separated list of targets to flash, interactive selection if
          left blank. By default all targets found in the release/zip/bin will
          be flashed.

          Example: stm32-fw,nrf51-fw

      --accept-bootloader-risk
          Don't ask before flashing an nRF51 bootloader+softdevice given with
          --bin. If that bootloader does not start, the Crazyflie can only be
          recovered with an SWD debug probe.

      --cold
          Use coldboot (i.e rescue mode) to flash the device

      --platform <PLATFORM>
          Firmware platform to use when cold-booting (skips connecting to running
          firmware). If not specified in cold-boot mode, you will be prompted to
          select one.

          Valid values: cf2 (Crazyflie 2.0 and 2.1), cf21bl, bolt, flapper, tag
```

### Flash examples

#### Releases

The following command will let you flash a release (which you select) and only flash the specified targets (which you select):

```text
cfcli bootload flash --release --targets
```

The following command will flash the 2025.12 release to the nRF51 (FW) and to the top Color LED deck:

```text
cfcli bootload flash --release 2025.12 --targets nrf51-fw,bcColorLedTop:col-fw
```

#### ZIP files

The following command will let you flash the firmware in a ZIP package and only flash the specified targets (which you select):

```text
cfcli bootload flash --zip my-fw.zip --targets
```

You can also specify exactly which targets to flash from the ZIP:

```text
cfcli bootload flash ---zip my-fw.zip --targets nrf51-fw,bcColorLedTop:col-fw
```

#### BIN files (and overloading)

When flashing BIN files any files you specify will overload the files
in the release or ZIP file. Since the bin files do not contain where
they should be flashed you can either set the target on the commandline
or leave it blank to select.

The following command will prompt you to select what target to flash the firmware
bin to:

```text
cfcli bootload flash --bin firmware.bin
```

If you want to flash one binary to one target without an interactive prompt,
select that target with `--targets`:

```text
cfcli bootload flash --bin lighthouse.bin --targets bcLighthouse4-fw
```

It's also possible to set the target directly and also to flash multiple bins. The command
below will prompt you for where you want to flash ```color-led-firmware.bin``` and will
then flash it to the selected target as well as flashing the ```nrf51-firmware.bin```
to the nRF51.

```text
cfcli bootload flash --bin nrf51-fw=nrf51-firmware.bin,color-led-firmware.bin
```

The bin parameter can be combined with either ```release``` or ```zip``` to flash firmware from these sources but overloaded with the binaries supplied. This command
will download and flash the ```2025.12``` release, but replace the nRF51 binary with
the ```custom-nrf51-firmware.bin``` file:

```text
cfcli bootload flash --release 2025.12 --bin nrf51-fw=custom-nrf51-firmware.bin
```

#### Flashing at a custom address or page

By default, BIN files are flashed at the start address reported by the bootloader.
You can override this by appending `@` followed by an address or page number to the
target key. A `0x` prefix indicates an address, a bare decimal number indicates a page.

Flash the STM32 firmware at a specific address:

```text
cfcli bootload flash --bin stm32-fw@0x08004000=custom-stm.bin
```

Flash the STM32 firmware at a specific page:

```text
cfcli bootload flash --bin stm32-fw@16=custom-stm.bin
```

This can be combined with other targets as usual:

```text
cfcli bootload flash --bin stm32-fw@0x08004000=custom-stm.bin,nrf51-fw=cf2_nrf.bin
```

#### Targets

- `stm32-fw` — STM32 main firmware, flashed via the Crazyflie bootloader. **Requires a radio URI** (USB is not supported for this target; use `select` or `--uri radio://…`).
- `nrf51-fw` — nRF51 radio/power firmware, flashed via the Crazyflie bootloader. **Requires a radio URI** (USB is not supported for this target).
- `nrf51-bootloader+softdevice` — nRF51 bootloader and softdevice, flashed via the Crazyflie bootloader before the nRF51 firmware. **Requires a radio URI**. See [Flashing the nRF51 bootloader](#flashing-the-nrf51-bootloader).
- `bcAI:esp-fw` — AI deck ESP32 firmware, flashed via the deck memory.
- `bcLighthouse4-fw` — Lighthouse deck firmware, flashed via the deck memory.
- `bcColorLedTop:col-fw` — Color LED deck (top) firmware, flashed via the deck memory.
- `bcColorLedBot:col-fw` — Color LED deck (bottom) firmware, flashed via the deck memory.
- `deckctrl-fw` — DeckCtrl firmware, flashed via the `DeckCtrlDFU` memory. Requires exactly one DeckCtrl deck attached.
- `deckctrl-cfg` — DeckCtrl configuration blob (as produced by `cfcli util deck-ctrl bingen`), flashed alongside the firmware.

#### Flashing the nRF51 bootloader

Releases and ZIP files carry the nRF51 bootloader and softdevice as one
`nrf51-bootloader+softdevice` binary. It is flashed before the nRF51 firmware,
and only when the Crazyflie has an older bootloader or softdevice than the
release.

A bootloader+softdevice given with `--bin` is always flashed. If that
bootloader does not start, the Crazyflie can no longer be flashed over the
radio and can only be recovered with an SWD debug probe, so `cfcli` asks
before flashing it. `--accept-bootloader-risk` flashes it without asking, and
is needed when running non-interactively. Replacing the bootloader erases the
start of the nRF51 firmware, so flash that in the same command:

```text
cfcli bootload flash --bin nrf51-bootloader+softdevice=sd130_bootloader.bin,nrf51-fw=cf2_nrf.bin
```

#### Recovery mode boot

In order to access the recovery mode booting use the ```--cold``` option. If
this is enabled the URI set using ```select``` will be disregarded and the
default will be used.

```text
cfcli bootload flash --release 2025.12 --cold
```

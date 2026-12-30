# perif

One open-source configurator for peripherals (mice, keyboards, headsets), so
you do not need a different vendor app for each of them.

**Status: spike.** This repository currently proves only the risky part,
talking to the hardware. There is no GUI, and only a handful of devices are
recognised. The name is provisional.

## Layout

- `crates/perif-core`: library that talks to devices.
- `crates/perif-cli`: thin command-line frontend (`perif`).
- `docs/devices.md`: devices identified so far.
- `docs/protocols/`: protocol notes, one file per device.

## Building

Windows is the only tested platform for now.

```
cargo build
cargo run -p perif-cli -- list
cargo run -p perif-cli -- mouse dpi get
cargo run -p perif-cli -- mouse dpi set 1600
cargo run -p perif-cli -- mouse rate get
cargo run -p perif-cli -- mouse rate set 1000
```

`mouse dpi get` reads the DPI stages of a Rapoo VT3 Pro Max through its 2.4G
dongle. `mouse dpi set` changes the DPI of the active stage and reads it back;
it accepts the values the vendor software offers (10 to 10050 in steps of 10,
then up to 45000 in steps of 50). `mouse rate get` reads the report (polling)
rate and `mouse rate set` changes it to one of 125, 250, 500, 1000, 2000,
4000 or 8000 Hz; only 1000 and 4000 Hz have been written to a real mouse so far. Close the vendor software first. Set `PERIF_TRACE=1` to see every report
exchanged.

## Safety

perif only sends packets that were observed coming from the vendor's own
software or found in its driver code. It never sends firmware, DFU or
bootloader commands.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

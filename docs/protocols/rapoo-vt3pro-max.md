# Rapoo VT3 Pro Max: configuration protocol

Status: **reading and writing the DPI work on real hardware.** Each statement is tagged with where it came from:

- **[desc]** read from the device's HID report descriptors with
  `cargo run -p perif-core --example hid_probe -- 24ae 1244`.
- **[obs]** input report observed from the device without sending anything.
- **[bin]** found in the vendor binary, `RapooGameDev.exe` 1.6.29 (32-bit,
  image base `0x400000`); addresses are virtual addresses in that build.
- **[hw]** measured on the VT3 Pro Max through its dongle on 2026-11-28 with
  `PERIF_TRACE=1 perif mouse dpi get` and `perif mouse dpi set`.
- **[3p]** stated by a third-party project and not independently checked here.

## Device

| | |
|---|---|
| Model | Rapoo VT3 Pro Max, named `VT3PRO MAX HSDM` by the vendor software |
| 2.4G dongle | `24AE:1244`, USB serial string `DONGLE_RTL_B-CUT_20240408` |
| Wired | not checked. The vendor's saved profile for this mouse stores PID `0x1215`; the default profile embedded in the executable stores `0x4415`. Which one the cabled mouse enumerates as is unknown. |
| Lighting | none: the embedded layout has `"hasLight": false` **[bin]** |
| Vendor software | RapooGameDev 1.6.29 (Qt 5) |
| Vendor driver class | `FDeviceVT3PROMaxHSDM_Wireless_BCut` (dongle), `FDeviceVT3PROMaxHSDM_BCut` (wired) **[bin]** |

### Why other Rapoo documentation applies

**[bin]** The RTTI class hierarchy in the vendor binary is:

```
FDeviceVT3PROMaxHSDM_Wireless_BCut
  <- FDeviceVT9AirHSDM_Wireless <- FDeviceVT9AirHSDM <- FDeviceVT9PRO
  <- FDeviceVT3S <- FDeviceV30W <- FDeviceVT960_Nordic_Wireless
  <- KDeviceVT950_Nordic_Wireless <- KDeviceVT950_Nordic <- KBaseDevice <- QObject
```

`FDeviceVT3PRO_HSDM_Wireless_BCut` (VT3 PRO) and
`FDeviceVT9PROHSDM_Wireless_BCut` (VT9 PRO) have the same parent, and the
virtual tables of all three classes are identical in all 87 slots. The three
models therefore run exactly the same driver code; they differ only in data set
by their constructors. Compared with the parent class, only slot 3 differs.

This matters because two open projects document that code path:

- [D3m0nZOnFire/mousectl](https://github.com/D3m0nZOnFire/mousectl) (MIT),
  driver `rapoo_vt3pro`, reverse engineered from the same RapooGameDev 1.6.29
  and reported by its author as checked on a VT3 PRO (`24AE:1231`), including
  writes.
- [OpenMouse mouse-protocol](https://github.com/OpenMouse-Project/mouse-protocol)
  (AGPL-3.0), with a capture from a VT9 Pro (`24AE:1205` / `24AE:4405`).

No code from either project is used in perif.

## Transport

All on USB interface 1 of the dongle.

| Collection | Report ID | Direction | Data length | Role |
|---|---|---|---|---|
| `0xFF00:0x000E` | `0xBA` | output and input | 31 bytes | Command channel **[desc]** |
| `0xFF00:0x0002` | `0xBB` | input | 6 bytes | Unsolicited status, about every 3 s **[desc][obs]** |
| `0xFF00:0x0002` | `0xBC` | input and output | 9 bytes | Unknown **[desc]** |
| `0xFF0B:0x0104` | `0x2A`..`0x2D` | input, output, feature | up to 60 bytes | Not used by perif, see Hazards **[desc]** |

**[bin]** A command is exchanged as follows (`0x01129480`, virtual slot 84 of
the wireless class):

1. Build a 32-byte zeroed buffer holding the frame.
2. Send it with `HidD_SetOutputReport`, report ID `0xBA`
   (`0x01128B80` -> `0x00FC6A30` -> `0x00FBD080`). The vendor code passes its
   32-byte buffer plus the report ID; the descriptor allows 31 data bytes, so
   the report on the wire is the ID followed by the first 31 bytes. How the
   wrapper trims the last byte has not been analysed.
3. Sleep 50 ms.
4. Up to three times: fetch the answer with `HidD_GetInputReport`, report ID
   `0xBA` (`0x01182B30` -> `0x00FC69A0` -> `0x00FBCA40`), and look at the first
   byte after the report ID. Sleep 50 ms after each attempt.
5. If the send failed or none of the three attempts returned status `0x01`,
   a fallback routine runs once (`0x01128D60` for reads, `0x01128C40` for
   writes): sleep 100 ms, send the **same frame** again through the same
   wrapper, sleep 50 ms, and poll up to three more times. It sends nothing
   else: no other report ID, no other handle, no reset or reconnect. So the
   vendor software itself may send a write frame twice.

**[bin]** For writes (slot 83, `0x01129200`) success means only that the
first byte of a fetched input report is `0x01`. The rest of the answer is
discarded: no echo, no checksum, no read-back. Both handles (output at
`dev+0x60`, input at `dev+0x64`) are opened from the same device path.

**[bin]** The length given to `HidD_SetOutputReport` is not the caller's 32
or 33 but a 16-bit field of the device object (`dev+0x1E`), which by its
position is the `OutputReportByteLength` from `HidP_GetCaps`; that
identification is an inference. With the 32-byte report length of the
descriptor, the wire report is the ID plus the first 31 frame bytes.

The answer is **not** delivered as an interrupt input report; it must be
requested with GET_REPORT(Input).

### Request frame

**[bin]** Built by `0x011825D0`. Offsets are within the report data, so the
report ID `0xBA` precedes byte 0 on the wire.

| Offset | Size | Field |
|---:|---:|---|
| 0 | 1 | Connection byte, copied from the device object (`this+0x1BC`). The dongle class constructor (`0x0110FCAC`) sets `0xA5`; the wired class constructor sets `0xFF`. |
| 1 | 1 | Command: `0xA4` read, `0xA5` write |
| 2 | 1 | Length of the block in bytes |
| 3 | 4 | Address, little endian |
| 7 | n | Data (writes only) |
| | | Zero padding up to 31 bytes |

There is no checksum and no handshake in this code path.

### Answer

**[bin]** `0x01182B30` classifies the first byte after the report ID:

| Status | Meaning in the vendor code |
|---|---|
| `0x00` | No answer yet (retry) |
| `0x01` | Answer ready; the buffer is copied out |
| `0x02` | Busy (retry) |

**[bin]** The DPI reader (`0x01177D10`) takes the block from offset 4 of the
answer, counted after the report ID: bytes 0..3 are status and header, the
payload starts at byte 4.

**[hw]** `HidD_GetInputReport` returns the answer **without** the report ID:
the status byte is the first byte of the buffer, and the block starts at byte
4. A captured exchange:

```
send  ba a5 a4 04 98 08 00 00 00 ... 00
busy  02 00 00 00 00 00 00 00 00 ... 00
recv  01 00 00 00 03 00 01 02 00 ... 00
```

Bytes 1..3 of the answer were `00 00 00` in every answer seen. They do not
echo the command, the length or the address, so an answer cannot be matched to
its request by content.

**[hw]** Until the dongle has processed a new frame, GET_REPORT(Input) keeps
returning the previous answer with status `0x01`. The busy state (`0x02`) is
short: polling every 4 ms, it was missed in 3 of 30 exchanges, where the fresh
answer simply replaced the old one. perif therefore accepts a ready answer if
busy was seen after the send **or** the report differs from the one held
before the send, and resends otherwise.

**[hw]** In 10 consecutive runs (30 exchanges) no frame was lost and every
block read back identical.

**[3p]** mousectl and OpenMouse report frame loss of up to 40 % and
occasional stale answers on the VT3 PRO and VT9 Pro. That was not reproduced
here, but the retry logic stays.

## Settings memory

Settings are read and written as blocks of an EEPROM-like address space.

| Address | Length used by vendor | Content | Source |
|---|---:|---|---|
| `0x0888` | 24 (`0x18`) | DPI X table | **[bin]** `0x01177D10` reads it with `A4`, length `0x18` |
| `0x08C8` | 24 (`0x18`) | DPI Y table | **[bin]** same function |
| `0x0898` | 4 | Active DPI stage in byte 0 | **[bin]** `0x01177FE0` rejects a stage greater than 7, reads the block (length 4), and builds a write frame (`A5`, length 4) with byte 0 replaced by the requested stage and bytes 1..3 copied from what it read |

**[3p]** Layout of the DPI tables per mousectl and OpenMouse: seven
little-endian `u16` DPI values, then a stage-count byte at offset 14.

**[hw]** Blocks read from the mouse:

| Address | Bytes |
|---|---|
| `0x0888` | `20 03 20 03 20 03 20 03 40 06 80 0c 20 03 06 00 03 00 01 02 50 ff 00 ff` |
| `0x0898` | `03 00 01 02` |
| `0x08C8` | `20 03 20 03 20 03 20 03 40 06 80 0c 20 03 06 00 55 00 00 00 ff ff ff ff` |

Decoded: stages 800, 800, 800, 800, 1600, 3200, 800; byte 14 is `06`; active
stage index 3, so the current DPI is 800. The seven values match the `dpiValue`
list in the vendor software's saved profile for this mouse, which confirms the
table layout. The saved profile's `currentIndex` is 1, not 3; the profile file
was last written on 2026-11-08 and is not updated when the DPI button on the
mouse is pressed, so this is not a contradiction. The meaning of the active-stage byte was
later confirmed on hardware, see "Verification of the write".

A 24-byte read is simply the 16-byte table followed by the next 8 bytes of
memory: bytes 16..19 of the `0x0888` block are the `0x0898` block. The meaning
of the bytes at `0x089C` and `0x08D8` is unknown.

**[3p]** Other blocks documented by those projects and not yet checked against
the binary here: `0x0880` polling rate, `0x0884` lift-off and motion sync,
`0x08C0` debounce, sleep and correction flags, `0x08C4` sensor angle.

### Frames perif sends to read the DPI

Derived only from the **[bin]** items above, and confirmed to be answered
**[hw]**. Full 32-byte output report: the report ID, then the 31 data bytes.

| Purpose | Bytes |
|---|---|
| Read active stage | `BA A5 A4 04 98 08 00 00` + 24 x `00` |
| Read DPI X table | `BA A5 A4 18 88 08 00 00` + 24 x `00` |
| Read DPI Y table | `BA A5 A4 18 C8 08 00 00` + 24 x `00` |

## Writing the DPI

**[hw]** Writing works: the frames below changed the DPI of the mouse.

### How the vendor software writes

**[bin]** Virtual slot 72 of the wireless class (`0x0117D1D0`) writes the DPI
tables. For the X table it builds one frame with the builder `0x011825D0`:
command `A5`, length `0x10`, address `0x0888`, and 16 data bytes:

| Data offset | Content |
|---:|---|
| 0..13 | Seven little-endian `u16` DPI values, unscaled. Enabled stages come first, in order; disabled stages are appended after them. |
| 14 | `6 - number of disabled stages`, i.e. the index of the last enabled stage |
| 15 | `0` |

If the current stage index is greater than byte 14, it then selects a stage
through slot 43 (below). It calls slot 82 (`0x011287E0`, which just returns
true) and sends the frame through slot 83. It then repeats the same with the
Y values at `0x08C8`. With `openDPIXY` off, which is the layout default for
this model, X and Y hold the same values.

**[bin]** Slot 83 (`0x01129200`) is the write counterpart of the read exchange
described under Transport: same mutex, same `HidD_SetOutputReport`, 50 ms
sleep, and up to three `HidD_GetInputReport` attempts waiting for status
`0x01`. There is no checksum, no unlock and no commit frame around it.

**[bin]** Slot 43 (`0x01177FE0`) selects the active stage: it rejects an index
above 7, reads the 4 bytes at `0x0898`, and writes them back (`A5`, length 4)
with byte 0 replaced by the stage index.

**[bin]** Slot 44 (`0x01178220`) is an older table writer that divides each
value by 50. The tables read from this mouse hold unscaled values (`20 03` =
800), so that path does not apply to this model and perif does not use it.

**[3p]** mousectl writes the same two 16-byte blocks with unscaled values on
the VT3 PRO.

### Values the vendor software offers

**[bin]** The layout JSON for `VT3PRO MAX HSDM` embedded in the executable's
Qt resources has, under `dpi`: `"number": 7, "minValue": 10, "maxValue":
45000, "stepValue": 10, "secMinValue": 10050, "stepValueSec": 50`. So: 10 to
10050 in steps of 10, then up to 45000 in steps of 50. perif refuses anything
else.

### What `perif mouse dpi set <dpi>` sends

It reads both tables and the active stage, replaces the active stage's value
in both tables, writes X then Y exactly as slot 72 does, and reads everything
back. Byte 14 is written back as read, byte 15 as `0`. The stage order, the
number of enabled stages and the active stage are not changed, so slot 43 is
never needed.

For 1600 DPI with the tables shown above (active stage index 3):

| Purpose | Bytes |
|---|---|
| Write DPI X table | `BA A5 A5 10 88 08 00 00 20 03 20 03 20 03 40 06 40 06 80 0C 20 03 06 00` + 8 x `00` |
| Write DPI Y table | `BA A5 A5 10 C8 08 00 00 20 03 20 03 20 03 40 06 40 06 80 0C 20 03 06 00` + 8 x `00` |

**[hw]** Captured on 2026-11-28 (`PERIF_TRACE=1 perif mouse dpi set 1600`):

```
send  ba a5 a5 10 88 08 00 00 20 03 20 03 20 03 40 06 40 06 80 0c 20 03 06 00 00 ... 00
recv  01 00 00 00 00 ... 00
send  ba a5 a5 10 c8 08 00 00 20 03 20 03 20 03 40 06 40 06 80 0c 20 03 06 00 00 ... 00
recv  01 00 00 00 00 ... 00
```

Both tables then read back as `20 03 20 03 20 03 40 06 40 06 80 0c 20 03 06
00`, and the active-stage block was untouched.

**[hw]** The answer to a write is status `0x01` followed by zeros, available
at the first poll (4 ms) with no busy state in between. Two consecutive
writes therefore produce identical answers, and the rule perif uses for reads
(busy seen, or report changed) cannot confirm the second one. In the first
hardware run that rule made perif send the Y frame eight times; the write had
taken effect the first time. perif now sends a write frame exactly once,
waits for a ready status, and relies on reading the block back. If the
tables read back do not hold the new value (a lost frame would otherwise
leave X and Y different), it writes both tables again, up to three times in
total, before reporting failure.

### Verification of the write

**[hw]** After `perif mouse dpi set 1600` on 2026-11-28:

- perif read both tables back with 1600 in the fourth stage, in the same run
  and in a separate `perif mouse dpi get`.
- The user confirmed the cursor moved faster.
- The vendor software, opened afterwards, showed 1600 on the fourth stage and
  saved `"currentValue": 1600` for it in its profile file, so it read the new
  value from the mouse.

The user then selected the first stage. perif read `0x0898` byte 0 as `0`,
and the vendor profile saved `"currentIndex": 0`. That confirms byte 0 of
`0x0898` is the zero-based active stage.

Not tested: whether the written value survives a power cycle of the mouse.

## Report (polling) rate

Status: read (`perif mouse rate get`) and write (`perif mouse rate set`)
implemented. On hardware the read and the write were checked at 1000 and
4000 Hz only.

**[bin]** The rate lives in the 4-byte block at `0x0880` (`b0 b1 b2 b3`):

| Byte | Role in the dongle class |
|---|---|
| `b0` | Rate code |
| `b1` | "8K state" flag, `1` or `0`; read by slot 40 (`0x01126B00`), written by slot 71 (`0x011284B0`) |
| `b2` | Rate code when the connection byte is `0xFF` (wired class); preserved by the dongle class |
| `b3` | Never interpreted |

**[bin]** Getter, slot 17 (`0x01126190`): reads `0x18` bytes at `0x0880`
(`A4`), takes `b0` and maps it through the tables at `0x01126384` /
`0x01126364` to an index. Setter, slot 45 (`0x01126BF0`): reads the 4 bytes
(`A4`, length 4, helper `0x01182530`), returns without writing if that read
fails, then writes them back (`A5`, length 4, address `0x0880`) with only
`b0` replaced, through slot 83. It calls nothing else: no commit, no other
address. Both take or return an index, not Hz:

| Index | Code (`b0`) | Rate |
|---:|---|---|
| 0 | `0x01` | 1000 Hz |
| 1 | `0x84` | 2000 Hz |
| 2 | `0x82` | 4000 Hz |
| 3 | `0x81` | 8000 Hz |
| 4 | `0x08` | 125 Hz |
| 5 | `0x04` | 250 Hz |
| 6 | `0x02` | 500 Hz |

The index-to-code column is the jump table at `0x01126EF4` and its inverse
in the getter. The index-to-Hz column comes from the compiled QML, where each
rate button calls `selectReport` with a constant (unit at file offset
`0x2F30790`); that the UI index reaches slot 45 unchanged was not traced end
to end, so the Hz column is strongly supported but not proven. It is
consistent with reading the code as an interval: without bit 7 in
milliseconds, with bit 7 in units of 125 microseconds (an inference).

**[bin]** When a profile is applied (`0x010B6A90`), the vendor software
writes `b1` from the profile's `support8k` flag (slot 71) before it writes
the rate.

**[bin]** Other device classes decode this block differently (`0x01175960`,
`0x011786E0`, not in this class's vtable), so the roles of `b0`..`b2` above
must not be assumed for other Rapoo models.

Frame perif sends to read the rate, the one the setter itself sends first:
`BA A5 A4 04 80 08 00 00` + 24 x `00`.

**[hw]** Read from the mouse on 2026-12-10, through the dongle, with the
vendor software closed:

```
send  ba a5 a4 04 80 08 00 00 00 ...
recv  02 00 00 00 00 ...                  (busy)
recv  01 00 00 00 82 00 84 ff 00 ...      (block 82 00 84 ff)
```

The saved vendor profile has `"reportDongle": {"index": 2}`,
`"report": {"index": 0}` and `"support8k": false`. So:

- `b0 = 0x82` with index 2 confirms that row of the table, and with it that
  the index the profile stores is the one the getter and setter use. The
  mouse was running at 4000 Hz with `b1 = 0`, so that rate does not need the
  "8K state" flag. 8000 Hz was not observed.
- `b2 = 0x84` does not match the profile's wired index 0 (`0x01`). The
  mouse has not been used on the cable in this work, so what `b2` holds while
  on the dongle is unexplained.
- `b3 = 0xFF`.

### Writing the rate

`perif mouse rate set <hz>` accepts the seven rates of the table and does
what the vendor setter does: read the block, replace `b0`, write the four
bytes back. Because answers do not say which block they hold and `b1`..`b3`
of the write come from the read, perif reads the block twice and writes
nothing unless both reads agree and `b0` is a known rate code. After the
write it reads the block back, up to twice, and sends the same frame again
(three times at most) if the block is not the one written. `b1` is written
back as read: perif does not touch the "8K state" flag.

**[hw]** Written on 2026-12-10, through the dongle, vendor software closed:

```
send  ba a5 a5 04 80 08 00 00 01 00 84 ff 00 ...
recv  01 00 00 00 00 ...                  (acknowledgement, first poll)
send  ba a5 a4 04 80 08 00 00 00 ...
recv  02 00 00 00 00 ...                  (busy)
recv  01 00 00 00 01 00 84 ff 00 ...      (block 01 00 84 ff)
```

One write frame was sent. A separate `perif mouse rate get` afterwards
reported 1000 Hz and the DPI tables were unchanged. This confirms that the
frame is accepted and stored. The vendor software, opened afterwards, showed
1000 Hz (reported by the user). That the mouse then actually reports at
1000 Hz was not measured.

**[hw]** On 2026-12-29 the rate was written back to 4000 Hz the same way:
one frame, `ba a5 a5 04 80 08 00 00 82 00 84 ff 00 ...`, acknowledged at the
first poll, and the block read back as `82 00 84 ff`, the value first read
from the mouse.

The rows for 125, 250, 500, 2000 and 8000 Hz are still static analysis only.

## Status report `0xBB`

**[obs]** Observed while idle: `bb b0 81 20 03 01 64`.

**[3p]** Per zbndev/rapoo_battery: byte 5 is the charging state (`01`
discharging, `02` charging, `00` in transition) and byte 6 the battery
percentage. The observation is consistent with a discharging mouse at 100 %.
The meaning of bytes 1..4 is unknown.

## Hazards

- **[3p]** OpenMouse reports that reading **feature report `0x2B`** on the
  `0xFF0B:0x0104` collection of a VT9 Pro disconnects the mouse until it is
  re-plugged. The `perif` command never opens that collection. The
  `hid_probe` example opens every collection of the device to print its
  descriptor and, when given a listen time, also waits for interrupt input
  reports on each; it never requests a feature report.
- **[bin]** The vendor package ships `RTKHIDKit.dll` (Realtek), whose exports
  include pairing, factory reset and firmware update (`RTKBTCtrlFactoryReset`,
  `RTKCFUAddImage`, ...), plus `FirmwareExe.exe` and `Qt_FwUpdates.dll`. Which
  HID collection those use is not established; `0xFF0B:0x0104` is the likely
  candidate. perif sends nothing there.

## Unknown

- Whether 8000 Hz needs the "8K state" flag, why `b2` of `0x0880` differs
  from the profile's wired rate, and what the firmware does with a rate code
  of `0`.
- The byte flag at `this+9` that aborts every exchange when set.
- Which PID the mouse uses on the cable.
- Bytes 1..3 of the active-stage block.
- Whether settings persist across a power cycle without a separate commit
  command. One third-party project mentions a commit command `0xA1`; nothing in
  the code analysed so far uses it.
- Reports `0xBC` and `0x2A`..`0x2D`.

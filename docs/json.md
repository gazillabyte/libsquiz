# JSON fields

Keys are lowercase. A field is left out when the chip does not record it, or records something invalid. Counters that can exceed 53 bits are strings of decimal digits, so that no JSON reader rounds them.

`cm_to_json` gives every section below except `metadata`. The `metadata` section comes first in a complete report.

## metadata

| Field | Type | Meaning |
| --- | --- | --- |
| `scanner` | string | The scanner, as named by the calling program |
| `schemaversion` | string | The schema version, from the calling program |
| `creator` | string | The program; `LTO Squiz` by default |
| `softwareversion` | string | The program's version, if given |
| `scantimestamp` | integer | UTC seconds since 1970 |
| `eventid` | string | A random UUID for this scan |
| `transport` | string | `rfid`, `scsi` or `unknown` |
| `readstatus` | string | `complete`, `partial`, `failed` or `unknown` |
| `cmupdated` | boolean or string | Whether this scan updated the chip; otherwise `"unknown"` or `"inapplicable"` |
| `leaderloaded` | boolean or string | Whether the tape leader was loaded; otherwise `"unknown"` or `"inapplicable"` |

## tape

| Field | Type | Meaning |
| --- | --- | --- |
| `manufacturer` | string | Cartridge manufacturer |
| `serial` | string | Cartridge serial number |
| `ltogeneration` | integer | 1 to 10 |
| `manufacturedate` | string | `YYYYMMDD` |
| `usagecount` | string | Number of loads or threads |
| `cm` | object | The chip, below |
| `capacity` | object | Partition 0: `maximumbytes`, `remainingbytes` and `usedbytes` (strings), and `partition` (0). If more remains than the maximum, `measurementsconsistent` is `false` and there is no `usedbytes` |
| `activity` | object | `lifetimewrittenbytes`, `lifetimereadbytes`, `lastmountwrittenbytes`, `lastmountreadbytes` (strings) |
| `initializationcount` | integer | Times the medium was initialized |
| `lengthmetres` | integer | Tape length |
| `widthtenthmillimetres` | integer | Tape width |
| `mediumtype` | string | `data`, `cleaning` or `worm` |
| `mediumtypecode` | integer | Instead of `mediumtype`, for any other code |
| `maximumcleaningcycles` | integer | Cleaning cartridges only |
| `app` | object | Application data, below |

### tape.cm

| Field | Type | Meaning |
| --- | --- | --- |
| `chipid` | string | Eight uppercase hexadecimal digits, in RF byte order. Always present |
| `type` | integer | Transponder type, 1 to 3 |
| `bytecount` | integer | Size of the image |
| `nominalcapacitybytes` | integer | Capacity in the chip's header |
| `usagecountsource` | string | Where `tape.usagecount` came from |
| `availablebytes` | string | Free space for application data |

### tape.app

| Field | Meaning |
| --- | --- |
| `ltfs` | Present only for LTO-5 or newer with an LTFS application name |
| `squiz` | Present only for a valid Squiz record |
| `applicationvendor`, `applicationname`, `applicationversion`, `applicationformatversion`, `usermediumtextlabel`, `owninghost`, `mamwrittendatetime`, `mediapoolname`, `mediapooladditionalinfo` | Standard host fields. They are inside `ltfs` instead when that is present |
| `unknown` | Attributes that were not recognized: `attributeid`, `format` (0 binary, 1 ASCII, 2 text), `readonly`, `bytecount` and `rawhex` |

`mamwrittendatetime` is `YYYY-MM-DDTHH:MM` as recorded, with no timezone.

### tape.app.ltfs

| Field | Type | Meaning |
| --- | --- | --- |
| `eligible`, `isltfs` | boolean | Always `true` here |
| `evidence` | string | How LTFS was recognized. The index on the tape is not checked |
| `volumechangereference` | object | `value` (string) and `reliable` (false if all bits are 0 or 1) |
| `volumecoherencyinformation` | object | `indexgeneration` and `indexblock` (strings), `acsiversion`, `changereferencematches` and `volumeuuidmatches`. A value that does not match, or has nothing to compare with, is in `recordedchangereference` or `recordedvolumeuuid` |
| `volumeuuid`, `mediapooluuid` | string | As recorded |
| `volumelockstate` | object | `code` and `meaning` |

### tape.app.squiz

| Field | Type | Meaning |
| --- | --- | --- |
| `version` | integer | 1 |
| `updatecounter` | integer | Updates made to the record |
| `owneruuid`, `reselleruuid`, `orderuuid` | string | Assigned identities |
| `dispatchtimestamp`, `lastscantimestamp` | integer | UTC seconds since 1970 |
| `barcode` | string | Up to 10 characters |
| `lastscanuuid` | string | Event UUID of the scan that made the last update |

## barcode

`value` is the barcode, and `source` says where it was recorded. If the chip has a blank barcode, only `source` is present.

## usage

An array of mounts, most recent first. Each entry from the chip's mount pages has:

- `pageversion`: the layout of the page.
- `drive`: `manufacturer` and `id`.
- `stats`: `suspendedwritesatappend`, `threadcount`, `datasetswritten` and `datasetsread` (strings), `writeretries`, `readretries`, `unrecoveredwriteerrors`, `unrecoveredreaderrors`, `suspendedwrites` and `fatalsuspendedwrites`.

If there are no usable mount pages, entries have `mountsago` (0 is the last mount) and `drive`.

## health

| Field | Type | Meaning |
| --- | --- | --- |
| `tapealertclear` | boolean | No TapeAlert flag is set |
| `tapealertflags` | array | Names of the flags that are set |
| `tapealertsource` | string | Where the flags were recorded |
| `unloadstatuscode` | integer | As recorded |
| `unloadstatus` | string | `normal` (0) or `abnormal` (1) |

A chip can record TapeAlert flags in two places. `tapealertclear` and `tapealertsource` then describe the previous-load flags. If those are clear but the cartridge status page has flags, `tapealertflags` still lists the status page's flags.

## media and drive

`media.servowritermanufacturer` names the maker of the servo writer. `drive.initializingmanufacturer` and `drive.initializingid` identify the drive that initialized the tape.

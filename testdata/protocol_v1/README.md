# Protocol v1 golden vectors

Both TSV files are ASCII with a one-line header. Read lines, strip the line
ending, and split on tabs. Hex is lowercase with two digits per byte and no
prefix or separators. Read unsigned numbers in decimal.

## vectors.tsv

The columns are `kind`, `name`, `hex`, and `expected`. Names are unique.
Split `expected` on spaces, then split each token at its first `=`.

| Kind | Bytes in the hex column | Expected fields |
| --- | --- | --- |
| `control` | Whole TCP frame, including its length prefix | Message name as `type`, then the body fields |
| `header` | Exactly 27 UDP media header bytes | Every field in the header |
| `media` | Whole UDP media datagram | Every field in the header. Payload is the remaining bytes |
| `udp_hello` | Whole UDP path-opening datagram | `version` |
| `qr` | Exact QR text bytes | `version`, `port`, and the ordered comma-separated addresses as `ips` |
| `access_unit` | Exact reassembled Annex-B frame | Length as `bytes` and comma-separated NAL unit types as `nal_types` |

An expected value of the form `reject=reason` requires rejection at the layer
named by `kind`. The reason describes which rule the row exercises and does
not require a matching implementation-specific error string. Treat the end
of a truncated TCP row as EOF. For valid rows, compare the decoded fields and
compare the encoded bytes to the original hex. For a `header` row, test the
header alone without requiring a payload.

## reassembly.tsv

Start a fresh receiver in the agreed stream state for each row. The columns
are `name`, `packets`, `advance_to_ms`, and `expected`. The `packets`
column is a comma-separated list of `media` row names with arrival times
appended as `@milliseconds`. Replay in listed order with a local clock
starting at zero, then advance to `advance_to_ms`. Apply any due expiry
before processing a packet.

Split `expected` on spaces to get the ordered reassembly events. Each event
ends with `@counter`. `frame=idr_frame@42` means counter 42 completed with
exactly the bytes of the named `access_unit` row. `drop=timeout@42` means
counter 42 was discarded at its deadline. The other drop reasons are
`superseded` for a newer counter, `metadata` for inconsistent header fields,
and `duplicate` for conflicting bytes at the same fragment index. Ignored
packets produce no events. Require exactly the listed events. A drop reason
describes the expected behavior and does not require a matching error string.

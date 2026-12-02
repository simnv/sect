# 03: Plain-text tokens

Status: ready-for-agent
Blocked by: 01

## Scope

Spec 7.3. Replace the stub of issue 01. Tokens: IPv4, IPv6 (all compressed forms, no false hits on times like `12:30:45`), prefixes, MACs (colon, dash, Cisco dotted), numbers with units, dates and times (ISO 8601, syslog, Cisco `*Mar  1 00:00:01.123`), URLs, quoted strings, log levels, Cisco `%FAC-SEV-MNEM` (severity 0-3 error, 4 warn, 5-6 info, 7 debug), the key of `key=value`, up/down words.

Hand-written byte scanner, no regex engine. These token scanners are shared: issues 05-08 reuse them for addresses, MACs, numbers and so on, so put them in a reusable module.

## Done when

Golden files for logs (syslog, Cisco logging, JSON-free app logs), `show` command output tables, and a free text file; 100 MB/s; linear-time test.

# DDD docs

DDD has two layers:

- The **protocol** is everything the server knows and enforces.
- A **pattern** is a convention among clients, built on the protocol, that
  the server never sees.

A doc depends only on docs below it: the protocol on nothing, and a
pattern on the protocol and other patterns, without cycles. Each doc lists
what it depends on. Start with [Protocol](./protocol.md).

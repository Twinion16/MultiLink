# Proposed amendment to ADR-0002 · Wintun loading and bindings

**Status** Proposed for owner decision. ADR-0002 remains accepted. This
draft carries no G3 or redistribution approval. The proposal is limited
to the Windows 11 x64 adapter boundary.

## Decision requested

Decide whether to keep the small direct Rust declarations for the pinned
Wintun 0.14.1 C API in place of the `wintun-bindings` package selected in
ADR-0002. Retain the official unmodified signed amd64 DLL, stable GUID,
protected installation path, Authenticode verification and file pin in
either case. The release owner must independently reverify the image.
The adapter still requires explicit approval before use.

## Why the draft diverged

The wrapper needs to verify a file before executing its loader entrypoint,
hold its protected path stable across that check, and control dependency
search. It resolves only the exports required for the adapter, session,
wait event and packet rings. The function table keeps the verified module
alive. The owner releases each borrowed packet before another operation,
ends the session before closing the adapter and unloads the library last.
A borrowed read event can join the same wait as shutdown and UDP. A
one-packet lookahead handles a partially drained ring.

Direct declarations made this sequence explicit and avoided adding a
runtime crate before the M3 handoff. They also put the ABI audit and
unsafe lifetime obligations on this project. These are implementation
reasons for owner review. They establish no measured speed advantage.

## Options for the owners

1. **Keep ADR-0002 as written.** Evaluate the binding's
   [load_from_library entry](https://docs.rs/wintun-bindings/latest/wintun_bindings/)
   with a reviewed, already verified module. Check loader flags, ownership
   transfer, dependency licenses, borrowed wait handles and any automatic
   loading paths against the selected version. This could reduce local
   unsafe code. If chosen, replace the private ABI table before integration.
2. **Approve a narrow exception for the direct ABI.** Keep the loader,
   session and packet pointer operations in their private modules. Require
   an independent ABI review against the [official Wintun header](https://git.zx2c4.com/wintun/plain/api/wintun.h?h=0.14.1)
   for export names, parameter widths, calling conventions, structure layout,
   module lifetimes, ring ownership and thread transfer. Repeat it for any
   driver, target or ABI update. Errors must release all acquired resources.
   A changed export or signature requires a reviewed update before use.

## Costs, evidence and reversal

A wrong declaration or invalid pointer lifetime can crash a privileged
process. Compile and Clippy checks cannot verify the ABI against a real
image. Cache-only revocation policy can deny an otherwise correctly pinned
file on a clean or offline machine. Keep both checks fail-closed and record
native evidence using the future [G3 plan](G3_TEST_PLAN.md). The opt-in
module stays outside the default build. CI only compiles and lints that
module. Portable tests cover synthetic decisions, waiting and packet queues.

The architecture owners should record the outcome in the shared decision
log after independent review. Declining this proposal keeps ADR-0002 in
force and blocks integration of the direct loader. The public PacketDevice
boundary, fake, plan and recovery tests can remain in use while the loader
is replaced.

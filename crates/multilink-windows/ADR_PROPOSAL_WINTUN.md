# ADR-0002 amendment · Wintun implementation notes

Both owners accepted option 2 for the Windows 11 x64 adapter. The
[amended ADR-0002](../../DECISIONS.md#adr-0002--wintun-layer-3-adapter)
controls, including its later trust and loading rules. A repeated independent
FFI/ABI review against the official header is mandatory before any G3 run.
G3 remains closed.

## Scope

Use direct Rust declarations for the pinned Wintun 0.14.1 C API instead
of the `wintun-bindings` package originally selected in ADR-0002.
Retain the official unmodified signed amd64 DLL, stable GUID,
protected installation path, Authenticode verification and pinned SHA-256.
The release owner must independently reverify the image.
The adapter still requires explicit approval before use.

## Why the owners chose direct bindings

The wrapper needs to verify a file before executing its loader entrypoint,
hold its protected path stable across that check, and control dependency
search. It resolves only the exports required for the adapter, session,
wait event and packet rings. The verified module stays loaded until the
process ends. The owner releases each borrowed packet before another operation,
and ends the session before closing the adapter.
A borrowed read event can join the same wait as shutdown and UDP. A
one-packet lookahead handles a partially drained ring.

Direct declarations made this sequence explicit and avoided adding a
runtime crate before the M3 handoff. They also put the ABI audit and
unsafe lifetime obligations on this project. The decision rests on loader
control and explicit ownership. Performance remains unmeasured.

## Options considered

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
image. Without cached revocation data the client loads the pinned file and
logs a warning. Every other trust problem blocks loading. Record native
evidence using the [G3 plan](../../docs/G3_TEST_PLAN.md). The opt-in
module stays outside the default build. CI only compiles and lints that
module. Portable tests cover synthetic decisions, waiting and packet queues.

If the independent review finds an ABI mismatch, block use until a fix
has been reviewed. The owners can reconsider the bindings package without
changing the public packet interface or recovery model.

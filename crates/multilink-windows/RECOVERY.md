# Startup and journal repair

## What the fake backend can prove

The rules for the real computer are at the end of this file.

A test restart preserves the same simulated OS, including a private generation
and intent digest for each owned write. The journal records the exact prior
value, previous owner and intended result. A SHA-256 checksum detects accidental
damage. Checksums do not authenticate a writer or confer ownership. The
folder does that: `PrivateFolder` refuses one that others can open, and only
one process can hold it.

The file data is flushed before publication. On Unix the directory is also
synced. On Windows the hard link publishes the name without replacing an
existing record, but the code cannot guarantee directory metadata persistence
through power loss. A lost intent or reappearing retired filename is possible.
Tests simulate process termination and lost files. Physical power loss and
Windows networking recovery require separate lab evidence.

Session::open validates the complete log and checks each independent live
owner against the key, current value, generation, digest and all predecessor
intents **before the first undo**. MissingIntent blocks startup when any
owned change lacks evidence, even if the directory is completely empty.
Journal indicates malformed input, checksum or ownership mismatch, or an
I/O error. Either failure prevents a connection. Gaps in generation numbers
alone are expected after a partial cleanup.

During replay, both capture routes must go before the DNS, IPv6 block,
endpoint bypasses, MTU or adapter address can be released. A failed removal
keeps the dependent intents. Retry cleanup after resolving the failure.
Independent undos can proceed within each group. An identical user
replacement loses the original marker. A replacement capture route on the
same adapter keeps the safeguards in place until its owner removes it.

## Operator repair for a simulated restart

1. Stop forwarding and block all connects. Keep the authoritative simulated
   OS and its independent ownership data. Stop every journal writer.
2. Preserve the entire suspect directory, including pending files, in place
   under private access. Record hashes and the error locally. Never upload
   contents, change a checksum, rename a bad file out of the way or discard
   a record to force startup.
3. Obtain an independently trusted, complete backup from the same connection.
   Provision a separate, empty, private local recovery directory. Call
   `Session::repair_from_backup(system, backup_dir, recovery_dir)` with the
   retained fake system. It checks the backup against live ownership before
   copying intents, then reopens the copy through the normal startup path.
   The backup and original evidence remain intact. The target must support
   hard links. Keep it exclusive through the final verification.
4. On any error, preserve the new directory too. For a complete published
   copy with failed undos, retry normal recovery against that copy. For a
   partial copy, start with another empty directory and the original trusted
   backup. Keep the connection blocked until replay succeeds and a second
   startup reports zero pending entries. Verify that external changes remain.
5. If either independent ownership or a complete backup is unavailable,
   stop automatic repair. An operator must reconcile ambiguous entries with
   the resource owner and independent pre-change evidence. A route tuple,
   adapter name, metric, address or DNS value alone cannot establish ownership.
   Restore a disposable lab VM from its approved clean checkpoint if evidence
   is inadequate. Keep the evidence outside that checkpoint under owner
   control. Never infer an undo from default values.

## What the real computer can prove

`FakeSystem` keeps ownership markers. Windows has none, so `apply::network`
compares each leftover with its intent, as ADR-0053 describes. Its tests use a
simulated Windows without markers.

`native::Windows` only reads. `native::Writer` can change settings. It exists
only with the feature `network-writer`, and nothing uses it yet. ADR-0054 lists
what it may change.

While the process runs, it also remembers its own changes. After a crash only
the journal counts, so a route that was removed and added again during a failed
server change is no longer recognised. It is a `/32` route to one server, is
left alone, and disappears when Windows restarts.

| Leftover | Ours if | Otherwise |
| --- | --- | --- |
| Route | Same adapter GUID, same boot number, created within 10 s after the intent | Left alone, and the intent is deleted. A `/1` route on our adapter keeps its intent until it is gone |
| Address, packet size, DNS | On our own adapter, same boot number | Left alone, and the intent is deleted |
| IPv6 and DNS filters | Never. They end with the process that made them, and the computer is unprotected from then on | Nothing to do |
| Any of these, but without a boot number | Cannot be decided | `RecoveryRequired`. Nothing is changed |

`RecoveryRequired` also blocks new connections. Restart Windows and try again:
the temporary routes are gone then, and the intents are deleted.

## Adapter and driver after a crash

`adapter.record` in the journal folder is the only proof that a leftover
Wintun adapter or driver is ours.

| Record | Found at the next start | Result |
| --- | --- | --- |
| None | Nothing | Start |
| None | An adapter with our GUID, or any Wintun driver | Refused |
| Finished | Our adapter or the recorded driver | Start |
| Finished | Another driver | Refused |
| Intent, no driver before | Nothing, our adapter, or one driver from the 120 s after the intent | Start, and the driver is recorded as ours |
| Intent, no driver before | An older or later driver, or more than one | Refused |
| For another GUID | Anything | Refused |
| Damaged | Anything | Refused |

A refusal changes nothing. The message names the driver or device. If it
belongs to another program, remove that program and its driver. If the record
is damaged, keep a copy of the folder and find out what happened before
deleting anything. Do not write a record by hand to get past a refusal.

The manual harness does not exist yet. The code that changes Windows settings
has never run and must not run before G3.

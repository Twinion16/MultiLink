# Startup and journal repair

## What the fake backend can prove

A test restart preserves the same simulated OS, including a private generation
and intent digest for each owned write. The journal records the exact prior
value, previous owner and intended result. A SHA-256 checksum detects accidental
damage. The owner must provide exclusive access to a private local directory.
Checksums do not authenticate a writer or confer ownership.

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

A future native backend must supply durable independent identity across
boots, including adapter GUID and resource generation. The simulated markers
exist solely in FakeSystem. Recreating a fresh FakeSystem from a snapshot
discards them and cannot recover ownership. Any native backend lacking this
evidence must block automated replay and new connections until owner review.
The manual harness and Windows mutation backend are pending G3.

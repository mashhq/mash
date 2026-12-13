---------------------------- MODULE ParserCache ----------------------------
\* One queue owner keeps a parser state in a manifest and an append-only log.
\* A manifest's abstract value is the exact prefix its parser state describes.
EXTENDS Naturals, Sequences
CONSTANTS KeepOldManifest, PublishEarly
VARIABLES log, manifest, pending, phase
vars == <<log, manifest, pending, phase>>
Values == {"a", "b"}
Seqs == {<<>>} \cup {<<x>> : x \in Values}
        \cup {<<x, y>> : x, y \in Values}
None == <<"none">>
Prefix(p, s) == Len(p) <= Len(s) /\ SubSeq(s, 1, Len(p)) = p

Init == /\ log = <<>> /\ manifest = None /\ pending = <<>> /\ phase = "idle"

\* Reopen truncates any unpublished tail before extending the retained log.
BeginAppend == /\ phase = "idle" /\ manifest # None /\ Len(manifest) < 2
               /\ \E value \in Values:
                    /\ pending' = Append(manifest, value)
                    /\ log' = SubSeq(log, 1, Len(manifest))
                    /\ manifest' = IF PublishEarly THEN pending' ELSE manifest
               /\ phase' = "appending"
AppendLog == /\ phase = "appending" /\ log' = pending /\ phase' = "written"
             /\ UNCHANGED <<manifest, pending>>

\* Rebuilds and compaction remove the old manifest durably before replacing
\* the log. A different prefix represents a re-read after a source rewrite.
BeginReplace == /\ phase = "idle" /\ pending' \in Seqs
                /\ manifest' = IF KeepOldManifest THEN manifest ELSE None
                /\ phase' = "invalidated" /\ UNCHANGED log
ReplaceLog == /\ phase = "invalidated" /\ log' = pending
              /\ phase' = "written" /\ UNCHANGED <<manifest, pending>>

\* Atomic manifest replacement follows the completed durable log write.
Publish == /\ phase = "written" /\ manifest' = pending /\ phase' = "idle"
           /\ UNCHANGED <<log, pending>>
Crash == /\ phase # "idle" /\ phase' = "idle" /\ pending' = <<>>
         /\ UNCHANGED <<log, manifest>>
Next == BeginAppend \/ AppendLog \/ BeginReplace \/ ReplaceLog \/ Publish \/ Crash
Spec == Init /\ [][Next]_vars
TypeOK == /\ log \in Seqs /\ manifest \in Seqs \cup {None} /\ pending \in Seqs
          /\ phase \in {"idle", "appending", "invalidated", "written"}
Recoverable == manifest = None \/ Prefix(manifest, log)
=============================================================================

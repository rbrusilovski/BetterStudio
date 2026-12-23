# 0017. Cancelling a tool

- **Status:** accepted (by Rik, 2026-12-23)
- **Date:** 2026-12-23
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2A
- **Supersedes:** none. It adds to 0005 (rules 3, 4 and 5), 0006 (rules 4 and 5) and 0008 (rule 6), as said below. The rest of each stands.
- **Amendment of 2026-12-23, waiting for Rik to confirm:** since 2E there is a tool that changes something, `asset.import` ([0018](0018-local-model-build.md)), so rule 4's "They change nothing", rule 6's 5 s and what rule 7 leaves to the reader no longer fit every tool. The coordinator decided this while Rik was away (hands-off); neither Rik nor Tay has accepted it yet. What is new in rules 4, 6 and 7 is marked. If it isn't accepted, `asset.import` has to change instead: it would answer `unknown` at 5 s while the model is still being added.

## Why

A tool can run for two minutes. Stage 2A asks that it can be cancelled, and that a program can tell "cancelled" from "finished", "refused" and "timed out" without reading a message. Two things are missing:

- **No way to ask.** The daemon reads nothing from a connection until the request on it is answered (0006 rule 4), so it notices neither a cancel nor a client that has gone.
- **No way to answer.** No error code in 0005 rule 5 is true of a cancelled run. By 0005 rule 8, a new code needs a new `envelope_version`, because older readers can't parse it.

## Decision

1. **Asking: one new frame,** `{"type": "cancel"}`, on the connection the request was sent on. It cancels every tool run sent before it on that connection and not yet answered. It gets no answer of its own: the run's one result says how it ended. With nothing to cancel, it does nothing. Request envelopes don't change.
2. **Answering: one new error code, `cancelled`.** The result is `failed`, and its error's `details.reason` is `cancel_requested`, or `daemon_stopping` when the daemon was told to stop. Over MCP, a call that the client itself cancels gets no answer, as MCP has it. A tool call that still waits in the MCP server when the client closes stdin has no result, so the server answers with its own error: the same code and details, and no `status`.
3. **A result with `cancelled` says `envelope_version` 2. Every other envelope still says 1.** Version 2 is version 1 plus this code, and an envelope says the lowest version that has what it holds. So a result's version can differ from its request's (0005 rule 3). `validate()` gets one more rule, R14 `cancelled_needs_version_2`. A request that says 2 is still refused, and the `welcome` still says 1.
4. **Only tools can be cancelled** (operations whose descriptor has `tool`). *(Amended 2026-12-23, to be confirmed; it said "They change nothing, so stopping one leaves nothing half done.":)* A read-only tool changes nothing, so stopping one leaves nothing half done. A tool that changes something can be cancelled until it starts to send its change. After that it goes on to its end, within its own time limit, and its result says what it read, or that nobody can tell. *(End of the amendment.)* Every other operation runs to its end, whatever its client sends or does, because 0010 rules 16 and 19 rely on that. One that waits behind a cancelled tool still runs if its client can be answered, for example when it closed only its sending side. If the whole connection has closed, the tool's result can't be delivered, and then the daemon drops what waits without running it, as it did before this record: a change that waited is not made. When an MCP client closes stdin, the server goes on for about 5 s, and does the calls that get their turn in that time.
5. **While a tool runs, the daemon keeps reading that connection.** If it closes, the run is cancelled, with every tool that waits behind it. A client that closes only its sending side counts as gone too. Requests that arrive meanwhile wait their turn, as before, but no more than 1,000 of them, or 16 MiB. A client that sends more, or one frame over that cap, has its tools cancelled and its connection closed once what came before is answered, because a cancel further on couldn't be found without keeping everything.
6. **There is one ending, and it is true.** A cancel that comes after the tool has finished changes nothing: the result says `succeeded`. The daemon answers at most 5 s after it reads a cancel, which it does at once while a tool runs. While another operation runs it reads nothing, so a cancel for a tool that waits behind one takes effect when that operation ends. If it can't confirm that everything is gone, it says so (`details.all_gone: false`). *(Amended 2026-12-23, to be confirmed:)* For a tool that changes something, the 5 s hold until it starts to send its change. If the daemon answers for a tool that is late, that change is never sent. A cancel after that is answered when the tool has read what is there. The tool itself must end by its `deadline_seconds`, counted from its start: the daemon doesn't cut it off. For `asset.import` that is 125 s. It usually takes a few seconds, about 35 s if the answer of the call that adds the model is lost, and longer if Studio can't be read either. `cancelled` means that nothing was added. Any other ending says what is in the place, or that nobody can tell (`unknown`).
7. **When the daemon is told to stop, it cancels every tool run at once** and waits for their programs to be gone. Other requests keep the 10 s of 0006 rule 5. *(Amended 2026-12-23, to be confirmed:)* A tool that has started to send its change gets those 10 s too. After that its client gets no result, and the outcome is unknown until it is read.
8. **`cancelled` exits 1** (0008 rule 6), as `timeout` does. The code in the result tells them apart.

Progress needs no format change. A front door knows how long it has waited and the tool's time limit, and says that every 5 s: the command line on stderr, the MCP server to a client that sent a progress token. Over MCP, a tool call that waits for the same client's earlier calls says that it waits. No other call shows progress.

**Who is affected:** only a client that runs a tool can ever get a version 2 result. One built before this record can't read it and says `internal`, "the daemon sent a bad frame". It never takes it for a success. BetterStudio's own older programs can meet one only when the daemon is stopped while their tool runs, since they can't send a cancel. Another client can also meet one by closing only its sending side, or by sending too much (rule 5). A front door sends `cancel` only for a tool and doesn't check the daemon's version. A daemon that has tools but not this record would take the cancel for a bad request and answer it, which shifts every later answer on that connection by one. So this has to be merged before the first real tool.

## What we didn't choose

- **Version 2 for every envelope.** Every client and saved example would change for a code that only a tool's caller can meet.
- **An existing code with `details.reason: "cancelled"`,** or a new optional field, which rule 8 allows without a new version. Every `failed` result needs a code (R2), and `timeout`, `internal` and `not_connected` would each be untrue. A program that reads only the code would be misled.
- **A new `status`.** 0005 keeps one status for every failure, with the code saying which.
- **Closing the connection as the only way to cancel.** It needs no format at all, but nobody then hears whether the run ended, or whether everything is gone.
- **A request ID in the envelope.** Requests on a connection run one at a time, so the connection already says which run is meant.

## What it costs

- A reader has to accept two result versions.
- One agent's calls through one MCP server still run one at a time (0014 rule 12). When that changes, a cancel may need to name its request.
- The next new code, status or change state has to choose between joining version 2 before it ships and taking version 3.

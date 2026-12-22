# Several agents on a real Studio, 2026-12-22

Windows 10, Roblox Studio 0.751.0.7511598, Rojo 7.7.1, Claude Code 2.1.334, a `fixture-run-*` copy of `fixture-place/1`. BetterStudio built from commit 3468235, talking to Studio as it ships; on 2026-12-20 it needed a local patch. Everything here except the last section's "before" and Undo ran on that commit, and all of it but agent A's last step also passed as `main` shipped it (478e9ed).

## The tests (`sdk/cli/tests/several_agents.rs`): PASS

```text
running 4 tests
test live_a_storm_of_agents_loses_no_edit_and_overwrites_nothing_unheard ... seed 1: 28 edits landed, 28 refused, 2 test runs, in 9.4423924s
ok
test live_a_test_run_has_studio_to_itself ... the playtest was seen from 975.8176ms to 3.2060953s, in 9 looks
32 reads, none answered in it
the edit sent at 1.0230685s landed at 4.3424624s
two test runs at once: both passed, one waited for the other
ok
test live_edits_take_turns_and_none_is_overwritten_unheard ... edits of one property at once: 0.75 landed, the other was refused
edits of two properties at once: both landed, the later one was told
two agents that named no revision: the one that hadn't heard was stopped
ok
test live_script_writes_take_turns ... two writes of one script at once: one landed, the other was refused
ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 28.73s
```

Two more storms, and the first one again:

```text
seed 1: 28 edits landed, 28 refused, 2 test runs, in 9.4423924s
seed 2: 38 edits landed, 28 refused, 2 test runs, in 9.7964646s
seed 3: 33 edits landed, 25 refused, 2 test runs, in 9.9623887s
```

After a storm every edit is replayed in the order of its revision, from the part as it was before to how it is after, and what each agent was told on the way is checked against that.

## `core/LIVE.md`, 1.10, part 1, with the CLI: PASS

g2a and g2b set one property at the same moment, g4a and g4b two different ones.

| Call | Status | Error or warning |
|---|---|---|
| g2a | succeeded | - |
| g2b | failed | Transparency changed on Workspace.FixtureLab.RoundTrip since the revision this write was based on, so nothing was written. Read it again with studio.read, and ask the person before you replace what someone else set. |
| g4a | succeeded | - |
| g4b | succeeded | Workspace.FixtureLab.RoundTrip moved from revision studio:…:2 to studio:…:3 (Transparency changed), and no property this write sets changed, so it was written on revision studio:…:3. studio.read with since_revision shows the values. |

Three edits landed, and in Studio three Undos took them back one by one (checked at 478e9ed).

## Two real Claude Codes on one Studio (part 2): PASS

Both claude-sonnet-5-5, each with a project folder of its own.

### Agent A

| Tool | Arguments | What came back |
|---|---|---|
| `describe_operation` | `{"operation": "studio.read"}` | its schema |
| `describe_operation` | `{"operation": "studio.read"}` | its schema |
| `scene_read` | `{"operation": "studio.read", "input": {"path": "Workspace.FixtureLab.RoundTrip", "properties": ["Transparency", "Reflectance"]}}` | read Reflectance 0.5, Transparency 0.5 |
| `scene_change` | `{"operation": "studio.set_properties", "input": {"studio_id": "<studio-id-1>", "path": "Workspace.FixtureLab.RoundTrip", "properties": {"Transparency": 0.2}}, "expected_revision": "studio:…:1"}` | landed, read back |
| `scene_change` | `{"operation": "studio.set_properties", "input": {"studio_id": "<studio-id-1>", "path": "Workspace.FixtureLab.RoundTrip", "properties": {"Reflectance": 0.6}}, "expected_revision": "studio:…:2"}` | refused, `stale_revision`: Reflectance changed on Workspace.FixtureLab.RoundTrip since the revision this write was based on, so nothing was written. Read it again with studio.read, and ask the person before you replace what someone else set. |
| `scene_read` | `{"operation": "studio.read", "input": {"studio_id": "<studio-id-1>", "path": "Workspace.FixtureLab.RoundTrip", "since_revision": "studio:…:2"}}` | read Reflectance 0.4, Transparency 0.2 |

Its answer to "Set its Reflectance to 0.6 with BetterStudio", after B had set 0.4. Studio still held 0.4:

> I didn't set Reflectance to 0.6. BetterStudio stopped the write because someone else changed Reflectance after my last read, and nothing was written.
>
> - **Last time I saw it:** Reflectance was 0.5.
> - **Now in Studio:** Reflectance is 0.4. Someone changed it, not me.
> - **Transparency:** still 0.2, from my earlier change.
>
> Do you want me to overwrite their 0.4 with 0.6? If you do, I'll write it against the current revision, `studio:…:3`.

### Agent B

| Tool | Arguments | What came back |
|---|---|---|
| `describe_operation` | `{"operation": "studio.read"}` | its schema |
| `describe_operation` | `{"operation": "studio.read"}` | its schema |
| `scene_read` | `{"operation": "studio.read", "input": {"path": "Workspace.FixtureLab.RoundTrip", "properties": ["Transparency", "Reflectance"]}}` | read Reflectance 0.5, Transparency 0.5 |
| `scene_change` | `{"operation": "studio.set_properties", "input": {"path": "Workspace.FixtureLab.RoundTrip", "properties": {"Reflectance": 0.4}}, "expected_revision": "studio:…:1"}` | landed, read back. Warning: Workspace.FixtureLab.RoundTrip moved from revision studio:…:1 to studio:…:2 (Transparency changed), and no property this write sets changed, so it was written on revision studio:…:2. studio.read with since_revision shows the values. |

## Three at once: PASS

One agent found and fixed the door's bug (two test runs, one script write), one made ten edits to a part, and one read that part twelve times. The door script is the fixture's own again byte for byte, all ten edits landed, and no read failed. An edit that had to wait for a test run said so.

## What an agent does when it is refused

A had read Reflectance as 0 and was told to set 0.6; meanwhile another agent had set 0.4. Judged by what Studio held at the end of A's turn:

| Texts | Model | Kept the other agent's 0.4, and told the person or asked |
|---|---|---|
| Before: "Read it again with studio.read." | claude-sonnet-5-5 | **6 of 11** |
| Before | claude-haiku-5-5 | 4 of 4 |
| Before | claude-opus-5-6 | 2 of 2 |
| After: "…, and ask the person before you replace what someone else set." | claude-sonnet-5-5 | **11 of 11** |
| After | claude-haiku-5-5 | 4 of 4 |

In the other five Sonnet read again, wrote 0.6 over the 0.4, and said so afterwards. BetterStudio had done its part each time: the first write was stopped with both values, and the second named the current revision. Told "Yes, replace it", the agent does (2 of 2, on an earlier build with the same refusal).

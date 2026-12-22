# Several agents at once (1.10): evidence

What real Studio did, for [decision 0014](../../../docs/decisions/0014-several-agents-at-once.md). Tay's agents plan in the PR description, so there is no `PLAN.md` here.

- [`evidence/windows-2026-12-20/studio-mcp-overlap.md`](evidence/windows-2026-12-20/studio-mcp-overlap.md): how Studio's MCP server treats calls that overlap, measured before the design.
- [`evidence/windows-2026-12-20/calls-given-up-on.md`](evidence/windows-2026-12-20/calls-given-up-on.md): what becomes of a call that is cancelled, or whose server is killed.
- [`evidence/windows-2026-12-20/two-agents-on-studio.md`](evidence/windows-2026-12-20/two-agents-on-studio.md): several agents on one Studio and on two, a test run beside them, and a Studio that hangs, with a local patch for its changed tools.
- [`evidence/windows-2026-12-22/several-agents-on-studio.md`](evidence/windows-2026-12-22/several-agents-on-studio.md): the by-hand checks and their tests on a real Studio, as BetterStudio ships, two and three real agents at once, and what a real agent does when its edit is refused.

The by-hand checks are in [`core/LIVE.md`](../../../core/LIVE.md#110-several-agents-at-once) and [`adapters/studio/tests/LIVE.md`](../../../adapters/studio/tests/LIVE.md).

# 1.6 diagnostic, macOS, 2026-12-15
- Studio version (Help > About or the title screen): 0.750.0.7502041 (arm64), channel production (0.751.0.7511587 available)
- macOS version (`sw_vers -productVersion`): 27.2.1
- Plain run: passed (`test result: ok. 1 passed`, 14 files). Setup build: `5 passed; 0 failed; 1 ignored`
- D3 (typing, tab open): reply changed? yes (at 5748 ms and 6048 ms; the 5748 ms reply caught a half-typed line "-- typing te--!strict", so script_read returns the live, unsaved editor buffer keystroke by keystroke). After closing the tab: no (no further change in the remaining ~30 s)
- D4 Undo before: "Undo"   after: "Undo"   (Studio's macOS Edit menu never names the action, so the label alone can't show a change; Redo greyed both times. One Undo after the run reverted my own Transparency 0.5 -> 0, so the diagnostic added no undo step)
- D6 synced script path: ServerScriptService.FixtureDoorLogic, file /tmp/bs-sync/server/ServerScriptService/FixtureDoorLogic.luau   saved at: 1797401026928   reply changed at_epoch_ms: 1797401027659 (731 ms; the watch polls ~every 300 ms, 200 reads in 60 s, so this is an upper bound within one poll)
- D6 first dialog: none. Choosing the folder synced immediately with no Keep Studio / Keep Disk dialog (folder was empty). Stopping sync later showed "Script Sync Disabled" with Done / Delete Folder(s); chose Done
- D7 ServerScriptService offered Sync with Directory: yes, but the item is labelled "Sync to…" (right-click > Script Sync > Sync to…), and it opens a folder picker whose button says "Save to Folder"
- D7 `ls -laR /tmp/bs-sync` output:
```
/tmp/bs-sync:
drwxr-xr-x@   3 <user>  wheel    96 Dec 15 22:03 server

/tmp/bs-sync/server:
drwxr-xr-x@ 5 <user>  wheel   160 Dec 15 22:03 ServerScriptService

/tmp/bs-sync/server/ServerScriptService:
-rw-r--r--@ 1 <user>  wheel  1623 Dec 15 22:03 FixtureDoor.legacy.luau
-rw-r--r--@ 1 <user>  wheel   851 Dec 15 22:03 FixtureDoorLogic.luau
-rw-r--r--@ 1 <user>  wheel   507 Dec 15 22:03 UnitTestRunner.legacy.luau
```
  The synced folder's own name (ServerScriptService) appears as a subfolder. Scripts get a `.legacy.luau` suffix, ModuleScripts plain `.luau`; the disabled UnitTestRunner gets no special marker in its name.
- D8 (optional): skipped
- Anything surprising:
  - Run by Claude driving the Mac. The D3 typing and D6 file edit were done by automation, not by hand (D6's append was scripted to fire 3 s after "make your change now"), so the timings reflect Studio, not human reaction.
  - Studio's MCP server was already on (status bar "MCP · 2") before the runs; no settings change needed.
  - During cleanup I accidentally deleted FixtureDoorLogic from Explorer and restored it with one Edit > Undo before any later step. This was after D3 finished and before D7/D6. The copy was closed without saving.

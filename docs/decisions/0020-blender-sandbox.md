# 0020. A sandbox around Blender

- **Status:** proposed. Rule 1 is settled by Rik (card, 2026-12-23 9:05 PM PT). Rules 3 and 4 each wait for an answer, under "Two open questions".
- **Date:** 2026-12-24
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2I (shapes 3B and 5B)
- **Supersedes:** none

## Why

BetterStudio never gives Blender a stranger's file, only a clean copy of it. But some crafted copies still crash Blender itself, and a crash can be a way in. Then the file's maker has whatever Blender has: the person's files, the network and every program they can start.

A sandbox has to come with the system, need no install and no administrator, ask nothing and leave nothing. We tried what macOS and Windows have on real Blender 5.2.5 and 5.3.0, with [a script that misbehaves on purpose](../../core/tests/support/sandbox/misbehave.py). What was tried, what it showed and what wasn't tried is in [the evidence](../survey/2I-blender-sandbox/README.md).

## Decision

1. **If the sandbox should work on a computer but can't start, BetterStudio refuses to run Blender.** It says why and what to do. Rik picked "Refuse to run" on the card "If the Blender sandbox should work on a computer but can't start, what should mesh.inspect do?". The other option was to run with a clear warning. So a macOS or Windows update that breaks the sandbox stops `mesh.inspect` until we fix it.
2. **Blender gets only what it needs, and everything else is refused.** That is its own program, the system's libraries and its run's folder. No network, no second program, no other program and no service of the system. Each allowance has its reason beside it. A new one needs a trial that shows Blender fails without it.
3. **macOS: `/usr/bin/sandbox-exec` with a profile of our own** ([the trial's](../../core/tests/support/sandbox/macos.sb)). It replaces itself with Blender, so the process that is watched and stopped stays the same one. Its `(deny default)` leaves a few kinds of question open, such as another program's arguments, so the profile refuses those by name. *Waits for question B.*
4. **Windows: a plain AppContainer without any capability.** *Waits for question A.*
   - **Each run has its own,** with a random name, so no run can open another's folder.
   - **It needs a profile,** a folder in the person's AppData and a few registry keys. Windows starts nothing in an AppContainer without one. BetterStudio deletes it after the run, and the next run clears what a killed daemon left.
   - **Rust's `Command` can't start it.** BetterStudio starts Blender with `CreateProcessW` and names the three handles it gets, so Blender inherits no other.
   - **A Blender outside Program Files doesn't start in it,** because Windows lets AppContainers read only there. BetterStudio changes no permission on Blender's folder. It refuses, and says to install Blender in the usual place.
5. **Attempts are judged from outside.** The test looks at the planted files, listeners and programs. What the script says counts only when it brings back a secret. Without a sandbox every attempt has to work, so a sandbox that does nothing can't pass.

## Two open questions, both for Rik or Tay

**A. On Windows, may a broken Blender still read Windows itself and other installed programs?**
Personal files, the project, the network and other programs are closed either way. What stays readable is most of `C:\Windows` and of both Program Files folders. That shows which programs are installed, and anything a program keeps beside itself. With no network, it can only leave inside Blender's answer.

- **Yes:** rule 4 stands, and `toolkit/README.md` says what stays readable. *Recommended.*
- **No:** Windows has no sandbox that fits. The less privileged kind of AppContainer could read exactly the same, and Blender took over 1 second longer in it. The permissions that allow it are Windows' own, and changing them takes an administrator. Rule 4 falls, pull request 4 stops, and Rik or Tay decide whether Windows runs without a sandbox, marked as off, or refuses.

**B. On macOS, may we use the built-in sandbox that Apple calls deprecated?**
Apple [says](https://developer.apple.com/forums/thread/777509) that a custom sandbox is unsupported and that its language was never documented for others. It still works, and other tools rely on it.

- **Yes:** rule 3 stands. The risk is an update that changes it. Each run checks its sandbox before it opens the file, so by rule 1 that gives a refusal and never a false "on". *Recommended.*
- **No:** we know of nothing else that works without an install. Apple's supported way is for an app's own maker, who signs it. Rule 3 falls, pull request 3 stops, and macOS gets the same choice as Windows above.

## What we didn't choose

- **The less privileged AppContainer:** no narrower and slower, as above.
- **Windows Sandbox, or a virtual machine:** not on Windows 10 Home, or an install.
- **A second account for Blender:** takes an administrator to make.
- **macOS's ready-made named profiles:** too wide, and macOS stops programs built with its version 27 tools that use them.
- **A permission on Blender's folder for a Blender elsewhere:** it would change a program the person installed, and stay behind if the daemon is killed.

## What it costs

- The macOS profile names Blender's needs as they are in 5.2 and 5.3. A new Blender or macOS can need another line, and until then its runs are refused. `.github/workflows/blender.yml` tries both Blenders whenever this code changes.
- A person with Blender outside Program Files has to move it.
- **It doesn't stop a false answer.** A broken Blender can still lie, or fill the disk within its folder.
- **Not proven yet:** Windows 10 Home and Tay's own PC, macOS 27 on Rik's Mac, eight runs at once, and a killed daemon. GitHub's computers can't show these. If a trial there fails, the rule for that system comes back here.

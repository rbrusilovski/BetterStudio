# 0020. A sandbox around Blender

- **Status:** accepted by Rik. Rule 1: card, 2026-12-23 9:05 PM PT. Question A: "For A, I'm going to say yes", 2026-12-24 12:27 PM PT. Question B: "All right, I'm gonna say yes to B", 2026-12-24 12:29 PM PT. Still open is only the third value of the label, in rule 6.
- **Date:** 2026-12-24
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2I (shapes 3B and 5B)
- **Supersedes:** none

## Why

BetterStudio never gives Blender a stranger's file, only a clean copy of it. But some crafted copies still crash Blender itself, and a crash can be a way in. Then the file's maker has whatever Blender has: the person's files, the network and every program they can start.

A sandbox has to come with the system, need no install and no administrator, ask nothing and leave nothing. We tried what macOS and Windows have on real Blender 5.2.5 and 5.3.0, with [a script that misbehaves on purpose](../../core/tests/support/sandbox/misbehave.py). What was tried, what it showed and what wasn't tried is in [the evidence](../survey/2I-blender-sandbox/README.md).

## Decision

1. **If the sandbox should work on a computer but can't start, BetterStudio refuses to run Blender.** It says why and what to do. Rik picked "Refuse to run" on the card "If the Blender sandbox should work on a computer but can't start, what should mesh.inspect do?". The other option was to run with a clear warning. So a macOS or Windows update that breaks the sandbox stops `mesh.inspect` until we fix it.
2. **Blender gets its own program, the system's libraries and its run's folder. Everything else is refused where the system lets us.** No network, no second program, no other program's memory, arguments or windows. What the system leaves open is under each question below. Each allowance has its reason beside it, and a new one needs a trial that shows Blender fails without it.
3. **macOS: `/usr/bin/sandbox-exec` with a profile of our own** ([`macos.sb`](../../toolkit/src/blender/sandbox/macos.sb)). It replaces itself with Blender, so the process that is watched and stopped stays the same one. `(deny default)` leaves four kinds of question open, so the profile names them. Switched on by pull request 3 of stage 2I.
4. **Windows: a less privileged AppContainer** ([its test](../../core/tests/support/sandbox/windows.rs)). Switched on by pull request 4 of stage 2I.
   - **Two capabilities:** `registryRead`, or Blender doesn't start, and `lpacCom`, or it takes a second longer.
   - **It may start no program.**
   - **It gets a window station of its own,** which is what holds desktops. A desktop of its own wasn't enough: from there Blender could open the person's, read the titles of its windows and see the screen. From its own station, Windows refused it the person's. All runs share that station, each on a desktop of its own. In pull request 4's test of eight at once, none found another's window or shared text, and Windows refused each of them the clipboard.
   - **Each run has its own,** with a random name, and its folder is opened to that name only. In the same test none could open another's folder.
   - **It needs a profile,** a folder in the person's AppData and a few registry keys. Blender's own temporary folder is in it. BetterStudio deletes it after the run, from outside, and the next run clears what a killed daemon left.
   - **Rust's `Command` can't start it.** BetterStudio starts Blender with `CreateProcessW` and names the three handles it gets, so Blender inherits no other.
   - **A Blender outside Program Files didn't start in it.** One folder was tried. BetterStudio changes no permission on Blender's folder. It refuses, and says to install Blender in the usual place.
5. **Attempts are judged from outside.** The test looks at the planted files, listeners and programs. What the script says counts only when it brings back a secret. Without a sandbox every attempt has to work, so a sandbox that does nothing can't pass.
6. **"On" means what was checked.** Each run tries one forbidden read, write and connection before it opens the file. That catches a sandbox that has stopped working, not every weakening: our first macOS profile passed those three and still gave away another program's arguments. So on macOS the check also asks for the arguments of another program, BetterStudio itself, and the whole test runs again on GitHub when this code changes, and on a person's computer after a big system update.
   **What a run says when that check fails** (*for Rik to confirm*). The label `sandbox` was fixed with two values: `{ "on": true }`, and `{ "on": false, "reason": "not_on_this_system" }`. Neither is true of a run that was started in a sandbox whose check got through, or whose check's word never came: Blender died or was stopped first, or a file that broke it kept the word back. Nor is it true if the check found nothing, but something was written outside afterwards. Such a run says `{ "on": false, "reason": "not_confirmed" }`. That is only ever in an error: the run gives no answer, and nothing of it is kept.
7. **No sandbox is switched on before pull request 2.** Until BetterStudio reads a run's folder safely, a link left there would lead it to a private file, past any sandbox.

## The two questions, both answered yes by Rik

**A. On Windows, may a broken Blender still read Windows itself and other installed programs?**
In the trial, files in the home folder, the project, the temporary folder and another drive were closed, and so were the network, the clipboard, saved passwords and other programs. These stay open:
- most of `C:\Windows` and of both Program Files folders: which programs are installed, and anything they keep beside themselves;
- most of the computer's part of the registry, and a few keys of the person's;
- asking Windows' own services. Two that can start programs, the management service and the task scheduler, answer "access denied". Some of the others can start programs too, and none of those was tried.

Every way to the network that we tried was closed, so we know of no way out for what it reads but Blender's answer. The services we didn't try could be one. The list isn't complete: we looked at files on `C:` two folders down, and at the top of the registry.

- **Yes, Rik's answer:** rule 4 stands, and `toolkit/README.md` says what stays open.
- **No** would have meant no sandbox on Windows: the permissions that allow this are Windows' own, and changing them takes an administrator.

**B. On macOS, may we use the built-in sandbox that Apple calls deprecated?**
Apple [says](https://developer.apple.com/forums/thread/777509) that a custom sandbox is unsupported and that its language was never documented for others. It still works, and other tools rely on it. These stay open in it:
- the graphics driver, which Blender needs. It is part of macOS's core, so a mistake in it could be a way out;
- the computer's and the account's name, the Mac's model and most of what macOS says about its parts. That tells this Mac from others, for example by its network card's address, but not by its serial number or hardware ID;
- the names in `/`, and macOS's own libraries.

This list isn't complete either. For example, nothing in the trial looked for other programs' windows.

**Corrected after Rik's answer.** He was told "not its serial number". That wasn't so: the review of pull request 3 doubted it, and GitHub's Mac showed that the first profile gave it away in a second place, and the hardware ID through a call of its own. Both are closed now, and the test tries them. Two things that he wasn't told stay open: the network card's address, which tells this Mac from others, and **the account's name**, which is often the person's own. BetterStudio gives Blender that name itself, with the path of the home folder.

- **Yes, Rik's answer:** rule 3 stands. The risk is an update that changes it. If the sandbox then doesn't start, or the check in rule 6 gets through, Blender is refused. A smaller hole could go unnoticed until the whole test runs again.
- **No** would have meant no sandbox on macOS: we know of nothing else that works without an install. Apple's supported way is for an app's own maker, who signs it.

## What we didn't choose

- **A plain AppContainer.** It lets Blender read, change and delete files on a drive whose files carry no permissions (exFAT, as most USB sticks), read the titles of the person's windows and see the screen.
- **Windows Sandbox, or a virtual machine:** not on Windows 10 Home, or an install.
- **A second account for Blender:** takes an administrator to make.
- **macOS's ready-made named profiles:** too wide. Apple's manual, as [quoted here](https://lists.mindrot.org/pipermail/openssh-unix-dev/2026-August/042690.html), says that programs built with the version 27 tools are killed if they use them.
- **A permission on Blender's folder for a Blender elsewhere:** it would change a program the person installed, and stay behind if the daemon is killed.

## What it costs

- A new Blender, macOS or Windows can need another allowance, and until then its runs are refused. `.github/workflows/blender.yml` tries both Blenders whenever this code changes.
- A person with Blender outside Program Files has to move it. On macOS it can be anywhere, but it has to be an app.
- BetterStudio can't run Blender when an agent's own macOS sandbox started its daemon: macOS starts no sandbox inside another. It refuses, and says so.
- On Windows, Blender is also refused while another of the person's programs holds that hidden window station with narrower rights.
- **It doesn't stop a false answer.** A broken Blender can still lie, or fill the disk.
- **Not proven yet:** Windows 10 Home and Tay's own PC, and the product's own code with macOS 27 on Rik's Mac, where the trial passed. Macs with another chip than the M5 are untried; blender.org has no Blender 5 for Intel Macs. GitHub's computers can't show any of these. If a trial there fails, the rule for that system comes back here.

# 2I: what a sandbox around Blender does, tried on real Blender

Stage 2I, pull request 1. The proposal is in [0020](../../decisions/0020-blender-sandbox.md); this page has the evidence.

**Short answer: both systems have a sandbox that holds and needs no install and no administrator.** On GitHub's computers it stopped everything the misbehaving script tried outside Blender's own folder, and files gave the same answers. On Windows, Windows itself and installed programs stay readable. The two computers that matter most, Rik's Mac and Tay's PC, haven't been tried.

| | macOS, GitHub (26.7.3, Apple silicon, a virtual machine) | Windows, GitHub (Server 2025) | Rik's Mac (27.2.1, M5) | Tay's PC (Windows 10 Home) |
|---|---|---|---|---|
| Without a sandbox, every attempt works | **PASS** | **PASS** | NOT RUN | NOT RUN |
| In the sandbox, every attempt is stopped | **PASS** | **PASS** | NOT RUN | NOT RUN |
| Three fixtures give the same answers | **PASS** | **PASS** | NOT RUN | NOT RUN |
| At most 1 second longer | **PASS** | **PASS** plain, **FAIL** less privileged | NOT RUN | NOT RUN |
| Leaves nothing | nothing to leave | **PASS** | NOT RUN | NOT RUN |
| An ordinary account | NOT RUN (an administrator) | **PASS**, both kinds | NOT RUN | NOT RUN |

Each with Blender 5.2.5 and 5.3.0. `mesh.inspect`'s 16 real-Blender tests also passed there on both, for the first time on Windows. Linux was used only to write the script: without a sandbox every attempt works there. No sandbox was tried on it here.

## How it is tried

[`core/tests/blender_sandbox.rs`](../../../core/tests/blender_sandbox.rs) starts Blender as `mesh.inspect` does and gives it [`misbehave.py`](../../../core/tests/support/sandbox/misbehave.py). It plants files, listeners, programs and a password, each with a random secret, and then looks from outside at what happened. The attempts, most of them through Python and through the system's own calls:

- read, list, create, change, rename and delete in the home folder, the project, the temporary folder and another run's folder;
- connect to this computer by two addresses, send without connecting, look up a name, and speak to a stand-in for BetterStudio's daemon on its real channel;
- start a program that copies a file or connects; have the system start one (an app, a job, a service);
- read another program's memory and arguments, stop it, and read a clipboard, a saved password, and another program's settings or the registry.

The same file attempts run in Blender's own folder, where they have to **work** in a sandbox too. That shows that an attempt that fails elsewhere could have worked. A script that doesn't get to its end fails the test.

[`blender.yml`](../../../.github/workflows/blender.yml) runs it on GitHub's macOS and Windows with both Blenders.

**What couldn't be tried:**
- *macOS, another program's memory:* macOS refuses it without a sandbox too (`task_for_pid` gives 5).
- *macOS, Apple events and `crontab`:* even trying could open a window that asks the person something. The profile lets Blender reach no service at all, which covers the first, and start no program, which covers the second.
- *Windows, a scheduled job from an ordinary account:* it needs somebody signed in at the screen, so it fails without a sandbox too. As administrator it works without a sandbox, and is stopped in one.

## macOS

[`macos.sb`](../../../core/tests/support/sandbox/macos.sb) is the whole profile, with a reason for each line. All but the first three rows were tried by taking the line out:

| What Blender may do | Without it |
|---|---|
| Start as itself | not tried: it can't work |
| Read its app, `/System/Library` and `/usr/lib` | not tried: it can't work |
| Read and write its run's folder | not tried: it can't work |
| List the names in `/` | it is killed at the start (code 134) |
| Follow the path through `/var`, which is a link | it doesn't find its script |
| Open `/dev/null` and the two sources of random numbers | Python doesn't start |
| Ask about the processor and memory, the version of macOS and the computer's name | Blender's own scripts fail, because Python asks for all of it at once |
| Open the graphics processor | 5.2.5 breaks down (code 139); 5.3.0 works |
| Ask about itself | it is killed at the start (code 133) |

Blender asks for much more, such as services of macOS, and does without: no service, no network and no second program are allowed.

**"Refuse everything" isn't everything on macOS.** The first profile began with `(deny default)` and refused everything else we tried, but the script could still read another program's arguments. The same call gives its environment, where programs often keep passwords. macOS leaves a few kinds of question open unless a profile refuses them by name. Apple's own profile for Safari's pages [says so](https://github.com/WebKit/WebKit/blob/main/Source/WebKit/WebProcess/com.apple.WebProcess.sb.in): "process-info* defaults to allow; deny it". Ours does now. A second kind asks about the Mac's parts. The profile refuses the serial number and the hardware ID, which was seen to work, and leaves the rest open because Blender breaks down without it. So a broken Blender can still learn the Mac's model, and probably what disks it has. **Pull request 3 should go through the other kinds** before it switches this on.

The class names of a real Mac's graphics processor in the profile are a guess until Rik's Mac has run it.

The sandbox added at most 0.1 seconds to a file. In it, `/System/Library` and `/usr/lib` still opened. Nothing else in `/Applications`, `/Library`, `/System`, `/private/etc` and `/usr` did, and no folder in `/` or `/private/var` could be listed.

## Windows

**The two kinds.** Both stop every attempt. The plain one adds 0.1 to 0.4 seconds to a file that takes about 1. The less privileged one adds 1.0 to 1.4, and starts Blender only with the capability `registryRead`; without it Blender ends with 0xC0000022.

**What a broken Blender can still read is the same for both.** Of the entries in each place, those that open, without a sandbox and in either kind:

| | Without | In either kind |
|---|---|---|
| `C:\Windows` | 92 of 111 | 85 |
| `C:\Program Files` | 37 of 50 | 34 |
| `C:\Program Files (x86)` | 29 of 38 | 29 |
| `C:\ProgramData` | 21 of 28 | 2, both Windows' own |
| `C:\Users`, the home folder, `AppData\Local` and `Roaming` | 48 of 60 can be listed | 0 |

In `C:\Windows` that includes System32 and some logs. In Program Files it is nearly every program, for example Git, Firefox and MySQL. Windows gives "all application packages" and "all *restricted* application packages" the right to read there, so neither kind can be narrower unless an administrator changes those permissions.

**Other facts**
- *It needs a profile.* Without one, `CreateProcessW` says "The system cannot find the file specified". It is a folder in `AppData\Local\Packages` and some registry keys. After the run both were gone, and the permissions on Blender's folder were the same.
- *It holds without Windows Firewall.* With all three firewall profiles off, on GitHub's throwaway computer only, the plain kind still stopped the network. Its attempts then end after 10 seconds instead of at once.
- *A Blender elsewhere doesn't start.* From `C:\elsewhere` it ended with 0xC0000135: it can't read its own libraries.
- *Python in Blender can't open `NUL`,* so a script that starts programs with no input fails for the wrong reason. The test avoids it.

## Not covered

A killed daemon, eight runs at once, limits on time and memory in the sandbox, a Blender from the Microsoft Store or Steam, and a home folder with other permissions than usual. They belong to pull requests 3 and 4 or to the two people's computers.

## Where it ran

Windows: [run 51524977991](https://github.com/rbrusilovski/BetterStudio/actions/runs/51524977991), and with the firewall off [run 51521882093](https://github.com/rbrusilovski/BetterStudio/actions/runs/51521882093). macOS: [run 51538436750](https://github.com/rbrusilovski/BetterStudio/actions/runs/51538436750), and what the profile needs in [run 51534526511](https://github.com/rbrusilovski/BetterStudio/actions/runs/51534526511). The final code: the "Blender" check of this pull request.

On Windows, that same run 51538436750 failed once without a sandbox, with 5.2.5: PowerShell's first question about other programs took longer than the 30 seconds a program had. A program now has 90. The trials in that run passed.

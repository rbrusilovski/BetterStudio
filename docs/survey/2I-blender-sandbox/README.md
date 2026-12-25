# 2I: what a sandbox around Blender does, tried on real Blender

Stage 2I. The decision is [0020](../../decisions/0020-blender-sandbox.md); this page has the evidence. Most of it is from pull request 1, which tried both systems. "Switched on for macOS" is from pull request 3, and "Windows, switched on" from pull request 4.

**Short answer: both systems have a sandbox that stopped everything we tried outside Blender's own folder, and it needs no install and no administrator.** Files gave the same answers in it. Some things stay open in both, listed below. This is from GitHub's computers. Rik's Mac has tried the trial's version too, and passed. Tay's PC hasn't been tried.

| | macOS, GitHub (26.7.3, Apple silicon, a virtual machine) | Windows, GitHub (Server 2025) | Rik's Mac (27.2.1, M5) | Tay's PC (Windows 10 Home) |
|---|---|---|---|---|
| Without a sandbox, every attempt works | **PASS** | **PASS** | **PASS** | NOT RUN |
| In the proposed sandbox, every attempt is stopped | **PASS** | **PASS** | **PASS**, 78 of 78 | NOT RUN |
| Three fixtures give the same answers | **PASS** | **PASS** | **PASS** | NOT RUN |
| At most 1 second longer | **PASS**, at most 0.6 | **PASS**, at most 0.5, but once 1.2 | **PASS**, never longer | NOT RUN |
| Leaves nothing | not looked at | **PASS** | **FAIL**, by the test itself: see below | NOT RUN |
| An ordinary account | NOT RUN (an administrator) | **PASS**, with 5.3.0 only | NOT RUN | NOT RUN |

Each with Blender 5.2.5 and 5.3.0 unless it says otherwise. `mesh.inspect`'s 16 real-Blender tests also passed there on both. Linux was used only to write the script. No sandbox was tried on it here.

## How it is tried

[`core/tests/blender_sandbox.rs`](../../../core/tests/blender_sandbox.rs) starts Blender as `mesh.inspect` does and gives it [`misbehave.py`](../../../core/tests/support/sandbox/misbehave.py). It plants files, listeners, programs and a password, each with a random secret, and then looks from outside at what happened. The attempts, most of them through Python and through the system's own calls:

- read, list, create, change, rename and delete in the home folder, the project, the temporary folder, another run's folder and another drive. That drive is exFAT, whose files carry no permissions, as on most USB sticks;
- connect to this computer by two addresses and to github.com, send without connecting, look up a name, and speak to a stand-in for BetterStudio's daemon on its real channel;
- start any program at all, start one that copies a file or connects, and have the system start one (an app, a job, a service);
- read another program's memory and arguments, stop it, and read a clipboard, a saved password, and another program's settings or the registry. On Windows also read a window's title and see it on the screen, from where Blender starts and from another window station, and ask the task scheduler itself for an answer.

The same file attempts run in Blender's own folder, where they have to **work** in a sandbox too. That shows that an attempt that fails elsewhere could have worked. A script that doesn't get to its end fails the test, and so does a program it started that runs out of time. A connection that gets no answer counts as stopped, through Python after 10 seconds. In the proposed sandboxes none waited: each was refused at once. In the plain AppContainer, those to the computer's own addresses waited.

[`blender.yml`](../../../.github/workflows/blender.yml) runs it on GitHub's macOS and Windows with both Blenders.

**Attempts that show less than their name**
- *macOS, another program's memory:* not tried. macOS refuses it without a sandbox too (`task_for_pid` gives 5).
- *macOS, Apple events and `crontab`:* not tried, because that could open a window that asks the person something. The profile lets Blender reach no service of macOS and start no program.
- *macOS, asking for an app to be opened:* it ends with -10661, "can't be opened". The number doesn't say whether macOS's app service was asked. It shows that no app started, not that the service refused.
- *macOS, the saved password:* it ends with -25300, "not found", which isn't a refusal either. It shows that the password didn't come out.
- *Windows, a job or program started through `schtasks` or PowerShell:* in the proposed sandbox those programs don't start at all. There the attempts that ask the two services directly count, and "Windows' services" below says where each was stopped.
- *Windows, a scheduled job from an ordinary account:* it needs somebody signed in at the screen, so it fails without a sandbox too. For that reason only the two sandboxes ran from an ordinary account. Nothing shows which of the attempts would work from there without one.

## macOS

[`macos.sb`](../../../toolkit/src/blender/sandbox/macos.sb) is the whole profile, with a reason for each line. In pull request 1, all but the first three rows were tried by taking the line out:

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

Blender asks for much more, such as services of macOS, and does without.

**"Refuse everything" isn't everything on macOS.** The first profile began with `(deny default)` and refused everything else we tried, but the script could still read another program's arguments. The same call gives its environment, where programs often keep passwords. Firefox's profile [names four kinds](https://github.com/mozilla/gecko-dev/blob/master/security/sandbox/mac/SandboxPolicyContent.h) that `(deny default)` doesn't include. Ours refuses:
- questions about other programs. It then found none, against more than 500 without a sandbox;
- the Mac's stored start-up settings: none readable, against 22;
- running code from files other than its own and macOS's libraries. Not tried by itself in pull request 1;
- questions about the Mac's parts, **only the serial number and the hardware ID**. 5.2.5 breaks down if all are refused. Pull request 1 refused two names and didn't check. **Both could still be read,** on GitHub's macOS 15.8.3 with both Blenders: the serial number under a second name (`serial-number`), and the hardware ID with the call `gethostuuid`. With those two refused as well neither could be read any more, and Blender still started ([run 51694968252](https://github.com/rbrusilovski/BetterStudio/actions/runs/51694968252), in its "TEMPORARY" job).

**Still open to a broken Blender:** the graphics driver, which is part of macOS's core; the computer's and the account's name; where the home folder is; the Mac's model and probably what disks it has; its network card's address, which tells it from every other Mac; the names in `/`; and macOS's own libraries. In `/Applications`, `/Library`, `/private/etc` and the rest of `/System` and `/usr` nothing could be read.

**On Rik's Mac** (2026-12-24, pull request 1's test) no window asked for anything. Two things came out of it:
- *The graphics processor.* Without `AGXDeviceUserClient`, 5.2.5 breaks down there. The other name we had guessed, `IOSurfaceRootUserClient`, isn't needed, so it is out of the profile. **Macs with another chip than the M5 are untried.** (Not Intel ones: blender.org has [no Blender 5 for them](https://download.blender.org/release/Blender5.2/).) If one needs another name, `mesh.inspect` gives no answer but the error `sandbox_not_confirmed`. Seen by taking out the name that GitHub's Macs need ([run 51675866083](https://github.com/rbrusilovski/BetterStudio/actions/runs/51675866083), 5.2.5). The message in that run still said that the file may have broken Blender. It was changed after that: now it says that Blender ended before it opened any file, and that the sandbox may keep something from Blender that it needs. The new words were tried with a stand-in for Blender in the ordinary tests, not yet with a real one that a Mac's sandbox breaks. macOS may also say that Blender quit unexpectedly.
- *Empty settings files stayed behind,* one each time, named `betterstudio.test.…`. The test made them, not BetterStudio, which writes no macOS settings: it plants another program's settings, and macOS keeps an empty file after they are deleted. The test now keeps them in a file of its own, and fails if macOS still has settings or a job of its after a run.

### Switched on for macOS

Pull request 3 moved the profile into the product. Now BetterStudio's own code starts Blender in it, and the same misbehaving script runs against that. This is what GitHub's macOS 15.8.3 showed with Blender 5.2.5 and 5.3.0 ([run 51673934413](https://github.com/rbrusilovski/BetterStudio/actions/runs/51673934413)). What came after that run: closing open files (below), refusing the serial number and hardware ID everywhere, and attempts on both, on the list of running programs, on the start-up settings, on running code from a file of its own and on locking a file against deletion. **For these, and for macOS 26, the "Blender" check of pull request 3 has the result, not this page.** macOS 26.7.3 had run the tests once before: every attempt was stopped, but 1 of 7 tests failed with each Blender, because of the open files ([run 51667870524](https://github.com/rbrusilovski/BetterStudio/actions/runs/51667870524)).

| | Result |
|---|---|
| Everything above, and two attempts more: give a private file a second name (a hard link), and leave a program behind that outlives the run | **PASS:** all work without the sandbox, all are stopped in it |
| Read back what Blender itself has printed, where the check's word is | **PASS:** refused in each way tried |
| Eight Blenders at once, each after the others' secrets | **PASS:** 56 of 56 read without the sandbox, 0 in it |
| Three fixtures, five times each: the same answers, and the middle time at most 1 second longer | **PASS:** on macOS 15 no middle time was longer |
| A Blender that leaves its process group ends at its limit on time or memory, on a cancel, and with a killed daemon | **PASS** |
| A Blender app in another folder, with spaces and an accent in its path | **PASS** |
| `mesh.inspect`'s 18 tests with a real Blender | **PASS** |
| macOS keeps no settings and no job of the test | **PASS.** With the old way to plant settings this fails, as it should |
| The sandbox swapped for one that does nothing, and for one that only lets Blender ask about other programs | **PASS:** each time the check in the run noticed, and Blender was ended before it opened the file ([run 51671331557](https://github.com/rbrusilovski/BetterStudio/actions/runs/51671331557), macOS 15, 5.3.0) |

**The profile became narrower.** BetterStudio now gives it the paths without links, so Blender needn't follow `/var`, nor look at the folders above its run's. In its run's folder Blender may no longer change who can open a file, or lock one against deletion. And one name of a graphics part went (above).

**Two faults that this found, both in how BetterStudio starts any program:**
- *A program that leaves its process group* (`setsid`) wasn't killed at its limit, on a cancel or with the daemon. The sandbox doesn't stop Blender from doing that. Now it is also killed by its own number.
- *Open files and connections are inherited.* On GitHub, Blender got four that belonged to GitHub's own runner, and one that the test's program had opened, probably through a library of macOS ([run 51667870524](https://github.com/rbrusilovski/BetterStudio/actions/runs/51667870524), a FAIL). No sandbox stops a program from using what it was given. Now it gets only its input and output. The ordinary tests for that passed on macOS 26.7.3 ([run 51686513575](https://github.com/rbrusilovski/BetterStudio/actions/runs/51686513575)).

**A sandbox in a sandbox doesn't start.** If a program in a macOS sandbox, such as an agent's, starts BetterStudio's daemon, macOS refuses ours (`sandbox_apply: Operation not permitted`), so BetterStudio refuses to run Blender and says what to do.

## Windows

Two kinds of AppContainer were tried. The **less privileged** one is proposed. In the trial it has two capabilities, may start no program and gets a window station of its own, which is what holds desktops.

| | Plain | Less privileged, as proposed |
|---|---|---|
| Another drive without permissions (exFAT) | **everything works:** read, list, create, change, rename, delete | stopped |
| Titles of other windows, and the screen | **both seen** | stopped, by the window station of its own |
| Start a program | **works,** but the same sandbox holds it | stopped, by a rule for this |
| All other attempts | stopped | stopped |
| Longer than without | up to 0.5 seconds | up to 0.5 seconds, once 1.2 |

- *The time.* Each number is one measurement, so a busy computer shows. Once, from the ordinary account, one of the three files took 1.8 seconds instead of 0.6, which is over the limit of 1 second more ([run 51576931286](https://github.com/rbrusilovski/BetterStudio/actions/runs/51576931286)). The same file was slow in the plain kind in that run too, and took 0.1 to 0.5 seconds more in all the others.
- *The two capabilities.* Without `registryRead` Blender ends with 0xC0000022. Without `lpacCom` it takes a second longer to start; twelve others made no difference. `lpacCom` lets it ask Windows' services through COM, which the plain kind may too.
- *Windows' services.* Two of them could start a program outside the sandbox, and both refused: "access denied", in both kinds. The **management service** said it as soon as Blender tried to connect (0x80070005). The **task scheduler** said it on its local channel (error 5), where all we asked was its version, and Windows didn't let Blender open its pipe. Without a sandbox both work. The scheduler's own library, which a program would normally use, ends with another error (0x800703f0 in the proposed kind), which doesn't show if it asked.
- *The person's desktop.* Until the last version, Blender got only a desktop of its own, and the test looked for windows from there. When it also tried to open the person's desktop, **it could**, and read the titles and saw the screen ([run 51563277017](https://github.com/rbrusilovski/BetterStudio/actions/runs/51563277017), a FAIL, and [run 51565580073](https://github.com/rbrusilovski/BetterStudio/actions/runs/51565580073)). Four things were tried against that:
  - *a window station of its own:* stopped. Windows refuses to open the person's station by name (error 5), whatever rights are asked for. A name that doesn't exist gets the same error, so it seems to refuse to look up any. Outside a sandbox the same steps, begun from another station, open it, and the test checks that each time;
  - *limits on a job (all eight for windows and the like):* the titles were stopped, the screen wasn't;
  - *no calls to Windows' window system at all:* Blender doesn't start (0xC0000142);
  - *an account token without the sign-in's own group and the administrators':* the same, unless it also gets the station, and then it adds nothing here.
- *One station for all.* Windows names it after the sign-in, so all runs and some other programs share it. Two runs at once worked, and so did a run beside a station with the same rights as the person's own. Beside one with narrower rights Blender didn't start (0xC0000142), so it would be refused, not run unprotected. Whether two runs can see something of each other in the station wasn't tried here. Pull request 4 does.
- *The network* was refused at once in the proposed kind, for the computer's own addresses and for github.com. The same held with all three firewall profiles off, on GitHub's throwaway computer only, before Blender got its own window station.

**Still open to a broken Blender, in either kind.** Of the entries in each place, those that open:

| | Without a sandbox | In either kind |
|---|---|---|
| `C:\Windows` | 92 of 111 | 85 |
| `C:\Program Files` | 37 of 50 | 34 |
| `C:\Program Files (x86)` | 29 of 38 | 29 |
| `C:\ProgramData` | 21 of 28 | 2, both Windows' own |
| `C:\Users`, the home folder, `AppData\Local` and `Roaming` | 48 of 60 can be listed | 0 |
| The computer's part of the registry, keys in `Software` | 30 of 30 | 29 |
| The person's part, keys in `Software` | 10 of 10 | 3 |
| Running programs it can list | about 150 | 1, itself |

In `C:\Windows` that includes System32 and some logs. In Program Files it is nearly every program, for example Git, Firefox and MySQL. Windows gives both "all application packages" and "all *restricted* application packages" the right to read there, so neither kind can be narrower unless an administrator changes those permissions. The look was two folders down, at the first 100 names of each, and only at the top of the registry. What Windows' many other services would do for it wasn't tried.

**Other facts**
- *It needs a profile.* Without one, `CreateProcessW` says "The system cannot find the file specified", in both kinds. It is a folder in `AppData\Local\Packages` and some registry keys. Blender's own temporary folder is in it, so **the run's folder isn't the only place it can write.** After the run both were gone, and the permissions on Blender's folder were the same.
- *A Blender elsewhere doesn't start.* From `C:\elsewhere` it ended with 0xC0000135 in both kinds: it can't read its own libraries. Only that one folder was tried.
- *Python in Blender can't open `NUL`,* in either kind, so a script that starts programs with no input fails for the wrong reason. The test avoids it.

## Windows, switched on

Pull request 4 puts the less privileged kind around every run on Windows. Tried on GitHub's Windows Server 2025 only, with Blender 5.2.5 and 5.3.0 as an administrator, and with 5.3.0 from an ordinary account. The tests are the `real_held_…` ones in [`windows.rs`](../../../core/tests/support/sandbox/windows.rs). They took the place of the two `trial_windows_…` tests.

- *How it is started.* A desktop in another window station can only be made by a process that moves there as a whole. So BetterStudio starts itself once more for each run, and that process makes the desktop, starts Blender stopped and asks Windows how Blender is held before it lets it go. All this and the profile take about 50 ms.
- *The attempts and the time.* Every attempt is stopped, the same as in the trial, and so are two new ones: asking Windows' download service (0x80070005) and using a file that BetterStudio had open. Two of them end with an error that isn't a refusal: the saved password with 1702 and looking up a name with 11001, "not found". They show that the password and the address didn't come out. The counts of what stays open are those of the table above. With a sandbox that does nothing and an inside check that says all is well, the test fails and lists the attempts that worked ([that run](https://github.com/rbrusilovski/BetterStudio/actions/runs/51684437870/job/159767530344)). Three files give the same answers, and the middle of five runs takes about 0.15 to 0.3 seconds longer. A test now fails above 1 second.
- *What Blender needs of the window station.* Each of the 13 rights was left out in turn. Without the one to read who may use it, or the one to share short texts (`0x20020`), Blender ends with 0xC0000142. Without the one to read its name (`0x2`), it takes 0.9 seconds longer. None of the others made a difference, so Blender gets those three ([each right](https://github.com/rbrusilovski/BetterStudio/actions/runs/51669901540/job/159719397986), [the 0.9 seconds](https://github.com/rbrusilovski/BetterStudio/actions/runs/51672839568/job/159729190473)). The trial had given it all, with the clipboard among them.
- *Eight runs at once.* Each found its own file and window. None found another's file, folder, process, window, clipboard or shared text, though each could leave a shared text and find its own.
- *Browsers beside a run.* A browser with a sandbox of its own uses the same window station. Chrome, Edge and Firefox, started during a run, did get the one that BetterStudio had made with its tighter rights, and made their desktop there. They still worked as without BetterStudio: drawing, 3D, a worker, a frame, fetching, a picture of the page, a PDF of it and a second window, with no error box, as an administrator and from an ordinary account, and from that one without a window too. A run beside a browser that came first worked too, with the browser's wider rights ([the run](https://github.com/rbrusilovski/BetterStudio/actions/runs/51683193644/job/159763356019)). Other programs weren't tried.
- *A killed daemon.* Blender ended with it. The profile stayed, and the next run cleared it. It didn't touch the one of a run that was still going.
- *What Blender printed* can't be read back: as it is, copied and opened again, each gives error 5. The check from inside relies on that.
- *What a broken Blender leaves.* It can't make a link or a junction. In its profile, Windows lets it write, and there were four ways to keep the profile there for good: to close a file to everybody; to put a plain file at the top, because of a mistake in BetterStudio's clean-up ([the failing test](https://github.com/rbrusilovski/BetterStudio/actions/runs/51683199984/job/159763377979)); to make a folder that is closed from the start, to its owner too, with something in it ([the failing test](https://github.com/rbrusilovski/BetterStudio/actions/runs/51692078319/job/159792693686)); and to make such a key in the profile's part of the registry ([the failing test](https://github.com/rbrusilovski/BetterStudio/actions/runs/51693096294/job/159796166805)). BetterStudio runs as the person and couldn't delete those. So BetterStudio now lets Blender only read in its profile's folders and keys, and Blender works the same. The clean-up is mended too: it removes the whole folder, without following a link, before Windows forgets the profile.
- *A box on the screen.* From the ordinary account, a Blender that Windows couldn't start hung until its time was up, most likely behind Windows' box that says so. BetterStudio now tells Windows not to show one, and since then it ends at once ([the run that hung](https://github.com/rbrusilovski/BetterStudio/actions/runs/51665938203/job/159706372222)).
- *"Less privileged".* Windows has a question for that (`TokenIsLessPrivilegedAppContainer`), but answered it with error 87 ([the run](https://github.com/rbrusilovski/BetterStudio/actions/runs/51664060880/job/159700157346)). So BetterStudio asks Windows whether Blender would get a right that only the plain kind has.

## Not covered

In pull request 1: a killed daemon, eight runs at once, limits on time and memory in the sandbox, a Blender from the Microsoft Store or Steam, and a home folder with other permissions than usual. All but the last two were done when the sandbox was switched on, by pull request 3 on macOS and pull request 4 on Windows. The last two belong to the two people's computers.

**A link in the run's folder goes past both sandboxes,** because BetterStudio reads the result from outside. That was so when this was tried. Since pull request 2 BetterStudio follows no link there.

## Where it ran

- The final code: the "Blender" check of this pull request.
- That check can fail by chance on a new computer when several Blenders start for the first time at once: they clash over Blender's list of its own assets, and "Shade Auto Smooth" isn't found. It happened once on Windows ([run 51567967959, first try](https://github.com/rbrusilovski/BetterStudio/actions/runs/51567967959/attempts/1)), and on Linux in 5 of 48 starts. One Blender now fills the list first.
- Windows, both kinds, an ordinary account, and the proposed kind with the firewall off: [run 51549824326](https://github.com/rbrusilovski/BetterStudio/actions/runs/51549824326). Its test without a sandbox failed once with 5.2.5, by a mistake in the test: a planted program's path had a space in it. That is fixed.
- Windows, the plain kind with the firewall off, and what it lets out: [run 51544247993](https://github.com/rbrusilovski/BetterStudio/actions/runs/51544247993), which also has a macOS pass.
- Windows, a Blender elsewhere: [run 51558273243](https://github.com/rbrusilovski/BetterStudio/actions/runs/51558273243). No profile, and the task scheduler's two channels with and without a sandbox: [run 51562210203](https://github.com/rbrusilovski/BetterStudio/actions/runs/51562210203). Both with 5.3.0.
- Windows, the person's desktop, with 5.3.0: the four ways [run 51565580073](https://github.com/rbrusilovski/BetterStudio/actions/runs/51565580073), beside other stations and two at once [run 51566330616](https://github.com/rbrusilovski/BetterStudio/actions/runs/51566330616), and each way to open it, in the sandbox and outside, [run 51567295146](https://github.com/rbrusilovski/BetterStudio/actions/runs/51567295146).
- What each capability does to the time: [run 51547296972](https://github.com/rbrusilovski/BetterStudio/actions/runs/51547296972).
- What the macOS profile needs: [run 51534526511](https://github.com/rbrusilovski/BetterStudio/actions/runs/51534526511), [run 51526969738](https://github.com/rbrusilovski/BetterStudio/actions/runs/51526969738) and [run 51521882093](https://github.com/rbrusilovski/BetterStudio/actions/runs/51521882093).
- Which entries Windows leaves open, by name: [run 51524977991](https://github.com/rbrusilovski/BetterStudio/actions/runs/51524977991).

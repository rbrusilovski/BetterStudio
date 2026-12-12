// Checks how Node's child_process handles .bat files on Windows (no Studio involved).
const { spawn, execFileSync } = require('node:child_process');
const [, , helloBat, longBat] = process.argv;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
(async () => {
  console.log('node', process.version);
  // 1. Spawn the .bat directly with shell:false (what the MCP TS SDK does).
  try {
    const p = spawn(helloBat, [], { shell: false });
    await new Promise((res) => { p.on('error', (e) => { console.log('1. direct .bat, shell:false -> error event', e.code); res(); }); p.on('exit', (c) => { console.log('1. direct .bat, shell:false -> exit', c); res(); }); });
  } catch (e) { console.log('1. direct .bat, shell:false -> threw', e.code); }
  // 2. Through cmd.exe /c, with a space in the path (like the user's profile folder).
  const out = await new Promise((res) => { const p = spawn('cmd.exe', ['/c', helloBat]); let s = ''; p.stdout.on('data', (d) => (s += d)); p.on('exit', (c) => res(`exit ${c}, stdout "${s.trim()}"`)); });
  console.log('2. cmd.exe /c "<path with space>" ->', out);
  // 3. Kill cmd.exe while the .bat's own child is running: does the grandchild survive?
  const p = spawn('cmd.exe', ['/c', longBat]);
  await sleep(1500);
  const kids = execFileSync('powershell', ['-NoProfile', '-Command', `(Get-CimInstance Win32_Process -Filter "ParentProcessId=${p.pid}").ProcessId`]).toString().trim().split(/\s+/).filter(Boolean).map(Number);
  console.log(`3. cmd.exe pid ${p.pid}, its children: ${kids.join(', ') || 'none'}`);
  p.kill();
  await sleep(1000);
  for (const k of kids) {
    const a = alive(k);
    console.log(`   after killing cmd.exe: child ${k} alive=${a}`);
    if (a) { process.kill(k); console.log(`   cleaned up orphan ${k}`); }
  }
})();

# Memory measurement: official Claude desktop app vs Rusel. Read-only, no admin rights. PowerShell 7.
# Start both programs yourself first and leave both untouched for 3 minutes before running this.
param([int]$Seconds = 60, [int]$Every = 5, [string]$Out = $PSScriptRoot)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Collections.Generic; using System.Text;
public static class MemNative {
  [StructLayout(LayoutKind.Sequential)] public struct EX2 {
    public uint cb, PageFaultCount;
    public UIntPtr PeakWS, WS, QPeakPaged, QPaged, QPeakNonPaged, QNonPaged, Pagefile, PeakPagefile, PrivateUsage, PrivateWS;
    public ulong SharedCommit; }
  [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(uint a, bool i, int pid);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll", EntryPoint="K32GetProcessMemoryInfo", SetLastError=true)] static extern bool Info(IntPtr h, ref EX2 m, uint cb);
  public static long PrivateWS(int pid) {
    IntPtr h = OpenProcess(0x1000, false, pid); if (h == IntPtr.Zero) return -1;
    try { var m = new EX2(); m.cb = (uint)Marshal.SizeOf(typeof(EX2)); return Info(h, ref m, m.cb) ? (long)m.PrivateWS : -1; }
    finally { CloseHandle(h); } }
  delegate bool Cb(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Cb c, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  public struct R { public int L, T, Ri, B; }
  // Size and state only; no window titles are read.
  public static string[] Windows(int pid) { var o = new List<string>();
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) { R r; GetWindowRect(h, out r);
        o.Add(string.Format("{0}x{1} minimised={2} foreground={3}", r.Ri-r.L, r.B-r.T, IsIconic(h), GetForegroundWindow()==h)); }
      return true; }, IntPtr.Zero); return o.ToArray(); }
}
'@

function Get-Groups {
  $all = Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name,ExecutablePath,CreationDate
  $by = @{}; foreach ($p in $all) { $by[[int]$p.ProcessId] = $p }
  $isDesk  = { param($p) $p.ExecutablePath -match '\\WindowsApps\\Claude_[^\\]+\\app\\Claude\.exe$|\\AnthropicClaude\\app-[^\\]+\\claude\.exe$' }
  $isCode  = { param($p) $p.Name -eq 'claude.exe' -and -not (& $isDesk $p) }
  $isRusel = { param($p) $p.Name -eq 'rusel.exe' }
  $map = @{}
  foreach ($p in $all) {
    # ancestor chain, nearest first; a parent must be older than its child (guards against reused ids)
    $chain = @(); $q = $p
    while ($chain.Count -lt 40) {
      $par = $by[[int]$q.ParentProcessId]
      if (-not $par -or $par.ProcessId -eq $q.ProcessId -or $par.CreationDate -gt $q.CreationDate) { break }
      $chain += $par; $q = $par }
    $underRusel = [bool]($chain | Where-Object { & $isRusel $_ })
    $underCode  = [bool]($chain | Where-Object { & $isCode $_ })
    $underDesk  = [bool]($chain | Where-Object { & $isDesk $_ })
    $g = $null
    if (& $isRusel $p) { $g = 'Rusel: rusel.exe' }
    elseif ($underRusel) {
      if ((& $isCode $p) -or $underCode) { $g = 'Rusel: Claude Code and children' }
      elseif ($p.Name -eq 'msedgewebview2.exe') { $g = 'Rusel: msedgewebview2.exe' }
      else { $g = 'Rusel: other children' } }
    elseif (& $isDesk $p) { $g = 'Official: desktop app' }
    elseif (& $isCode $p) { $g = 'Official side: Claude Code' }
    elseif ($underCode) { $g = 'Official side: children of Claude Code' }
    elseif ($p.Name -eq 'cowork-svc.exe') { $g = 'Official side: helper service' }
    elseif ($underDesk) { $g = 'Official: other children of desktop app' }
    elseif ($p.Name -match '^(vmmem.*|vmwp\.exe)$') { $g = 'VM processes (owner not proven)' }
    if ($g) { $map[[int]$p.ProcessId] = [pscustomobject]@{ Group = $g; Name = $p.Name; Start = $p.CreationDate } }
  }
  $map
}

$rows = [Collections.Generic.List[object]]::new()
$sw = [Diagnostics.Stopwatch]::StartNew()
$n = [int]($Seconds / $Every) + 1
for ($i = 0; $i -lt $n; $i++) {
  $wait = $i * $Every * 1000 - $sw.ElapsedMilliseconds
  if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
  $t = $sw.Elapsed.TotalSeconds
  $map = Get-Groups
  $perf = @{}
  Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Property IDProcess,Name,WorkingSetPrivate |
    Where-Object { $_.Name -notin '_Total','Idle' } | ForEach-Object { $perf[[int]$_.IDProcess] = [int64]$_.WorkingSetPrivate }
  foreach ($id in $map.Keys) {
    $gp = Get-Process -Id $id -ErrorAction SilentlyContinue
    $cpu = $null; try { $cpu = $gp.TotalProcessorTime.TotalSeconds } catch {}
    $rows.Add([pscustomobject]@{ Sample = $i; T = [math]::Round($t,2); Took = [math]::Round($sw.Elapsed.TotalSeconds - $t,2)
      Group = $map[$id].Group; Id = $id; Name = $map[$id].Name; Start = $map[$id].Start
      PrivWS = $perf[$id]; Commit = $gp.PrivateMemorySize64; WS = $gp.WorkingSet64; Cpu = $cpu })
  }
}
$rows | Export-Csv "$Out\samples.csv" -NoTypeInformation

function Median($v) { $s = @($v | Sort-Object); $c = $s.Count; if ($c % 2) { $s[($c-1)/2] } else { ($s[$c/2-1] + $s[$c/2]) / 2 } }
"Samples: $n, timing: " + (($rows | Group-Object Sample | ForEach-Object { $_.Group[0].T }) -join ', ')
"Missing values: PrivWS=$(@($rows | Where-Object { $null -eq $_.PrivWS }).Count) Commit=$(@($rows | Where-Object { $null -eq $_.Commit }).Count) CPU=$(@($rows | Where-Object { $null -eq $_.Cpu }).Count)"
$summary = foreach ($g in $rows | Group-Object Group | Sort-Object Name) {
  $per = foreach ($s in 0..($n-1)) {
    $x = @($g.Group | Where-Object Sample -eq $s)
    [pscustomobject]@{ N = $x.Count; PrivWS = ($x | Measure-Object PrivWS -Sum).Sum / 1MB; Commit = ($x | Measure-Object Commit -Sum).Sum / 1MB; WS = ($x | Measure-Object WS -Sum).Sum / 1MB } }
  # CPU: last minus first reading per process; time before first and after last sighting is not counted
  $cpu = 0; foreach ($p in $g.Group | Group-Object Id) { $m = $p.Group | Measure-Object Cpu -Minimum -Maximum; $cpu += $m.Maximum - $m.Minimum }
  $o = [ordered]@{ Group = $g.Name; Procs = "$(($per.N | Measure-Object -Minimum).Minimum)-$(($per.N | Measure-Object -Maximum).Maximum)" }
  foreach ($k in 'PrivWS','Commit','WS') { $m = $per.$k | Measure-Object -Minimum -Maximum; $o[$k] = '{0:N1} / {1:N1} / {2:N1}' -f (Median $per.$k), $m.Minimum, $m.Maximum }
  $o.CpuSec = [math]::Round($cpu,2); [pscustomobject]$o }
"`nMB, median / min / max of the per-sample group sums (WS counts shared pages more than once)"
$summary | Format-List
$summary | Export-Csv "$Out\summary.csv" -NoTypeInformation

"Last sample, per process (MB)"
$rows | Where-Object Sample -eq ($n-1) | Sort-Object Group,Id | ForEach-Object {
  '{0} | {1} {2} | privWS {3:N1} | commit {4:N1} | WS {5:N1}' -f $_.Group,$_.Name,$_.Id,($_.PrivWS/1MB),($_.Commit/1MB),($_.WS/1MB) }

"`nCross-check against GetProcessMemoryInfo (PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize)"
$last = $rows | Where-Object Sample -eq ($n-1)
$targets = @($last | Where-Object Group -eq 'Rusel: rusel.exe') + @($last | Where-Object Group -eq 'Official: desktop app' | Sort-Object PrivWS -Descending | Select-Object -First 1)
foreach ($p in $targets) {
  $a = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($p.Id)").WorkingSetPrivate
  $b = [MemNative]::PrivateWS($p.Id)
  if ($b -le 0) { "$($p.Name) $($p.Id): second source unavailable" }
  else { '{0} {1}: CIM {2:N1} MB, API {3:N1} MB, difference {4:N1} %' -f $p.Name,$p.Id,($a/1MB),($b/1MB),(100*($a-$b)/$b) } }

"`nWindows and running time"
$now = Get-Date
foreach ($g in 'Official: desktop app','Rusel: rusel.exe') {
  $ps = $last | Where-Object Group -eq $g; if (-not $ps) { "$g not running"; continue }
  $up = $now - ($ps.Start | Sort-Object | Select-Object -First 1)
  "$g up {0} h {1} min {2} s" -f [int][math]::Floor($up.TotalHours),$up.Minutes,$up.Seconds
  foreach ($p in $ps) { [MemNative]::Windows($p.Id) | ForEach-Object { "  $($p.Name) window $_" } } }
$os = Get-CimInstance Win32_OperatingSystem
"RAM total {0:N0} MB, free {1:N0} MB" -f ($os.TotalVisibleMemorySize/1024),($os.FreePhysicalMemory/1024)

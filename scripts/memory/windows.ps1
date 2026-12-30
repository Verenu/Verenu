# Answers one line of JSON per question from platform.mjs.
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Verenu {
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("psapi.dll", SetLastError = true)] static extern bool QueryWorkingSet(IntPtr process, IntPtr buffer, int size);
    [DllImport("psapi.dll", SetLastError = true)] static extern bool GetProcessMemoryInfo(IntPtr process, ref Counters counters, int size);
    delegate bool Each(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr data);
    [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr window, out int pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);

    [StructLayout(LayoutKind.Sequential)] struct Counters {
        public uint Size, PageFaults;
        public UIntPtr PeakWorkingSet, WorkingSet, PeakPagedPool, PagedPool, PeakNonPagedPool, NonPagedPool, Pagefile, PeakPagefile, Private;
    }

    // Proportional, private, resident and committed bytes. Windows counts at most 7 sharers per page, so
    // pages that more processes share come out too large, never too small.
    public static long[] Memory(int pid) {
        IntPtr process = OpenProcess(0x0410, false, pid);
        if (process == IntPtr.Zero) return null;
        try {
            var counters = new Counters { Size = (uint)Marshal.SizeOf(typeof(Counters)) };
            GetProcessMemoryInfo(process, ref counters, (int)counters.Size);
            int entries = (int)((ulong)counters.WorkingSet / 4096) + 4096;
            for (int attempt = 0; attempt < 8; attempt++, entries += entries / 2) {
                int size = (entries + 1) * IntPtr.Size;
                IntPtr buffer = Marshal.AllocHGlobal(size);
                try {
                    if (!QueryWorkingSet(process, buffer, size)) {
                        if (Marshal.GetLastWin32Error() == 24) continue;
                        return null;
                    }
                    long count = Marshal.ReadIntPtr(buffer).ToInt64();
                    double shared = 0; long owned = 0;
                    for (long i = 1; i <= count; i++) {
                        long block = Marshal.ReadIntPtr(new IntPtr(buffer.ToInt64() + i * IntPtr.Size)).ToInt64();
                        long sharers = (block >> 5) & 7;
                        if (((block >> 8) & 1) == 0) owned += 4096; else shared += 4096.0 / Math.Max(1, sharers);
                    }
                    return new long[] { owned + (long)shared, owned, count * 4096, (long)(ulong)counters.Private };
                } finally { Marshal.FreeHGlobal(buffer); }
            }
            return null;
        } finally { CloseHandle(process); }
    }

    public static IntPtr MainWindow(int root) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, data) => {
            int pid; GetWindowThreadProcessId(window, out pid);
            if (pid != root || !IsWindowVisible(window)) return true;
            var title = new StringBuilder(200); GetWindowText(window, title, 200);
            if (title.ToString() != "Verenu") return true;
            found = window; return false;
        }, IntPtr.Zero);
        return found;
    }
    public static void Close(IntPtr window) { PostMessage(window, 0x0010, IntPtr.Zero, IntPtr.Zero); }
}
'@

# Everything below this run's Verenu. WebView2 can start its own first process outside of that tree. It
# keeps its data in this run's folder, which tells it apart from the one of an installed Verenu.
function Family([int]$root, [string]$folder) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CreationDate, CommandLine
    $start = ($all | Where-Object ProcessId -eq $root).CreationDate
    # Without this, a process that got the number after a crash would pass as Verenu.
    $known = $script:owned[$root]
    if ($null -eq $start -or ($known -and $known -ne $start)) { throw 'Verenu is gone' }
    $script:owned = $family = @{ $root = $start }
    $data = '--user-data-dir="?' + [regex]::Escape($folder) + '\\'
    do {
        $grown = $false
        foreach ($one in $all) {
            $id = [int]$one.ProcessId
            if ($family.ContainsKey($id) -or $one.CreationDate -lt $start) { continue }
            $webview = $one.Name -eq 'msedgewebview2.exe' -and $one.CommandLine -match $data
            # A process keeps its parent's number after that ended, and a later one can get the number.
            $parent = $family[[int]$one.ParentProcessId]
            if ($webview -or ($parent -and $parent -le $one.CreationDate)) { $family[$id] = $one.CreationDate; $grown = $true }
        }
    } while ($grown)
    $all | Where-Object { $family.ContainsKey([int]$_.ProcessId) }
}

# Ends what is left of this run. A number that another process has by now does not count, and cannot
# change hands between the look and the end, because Windows keeps it while the handle is open.
function End-Owned {
    foreach ($id in $script:owned.Keys) {
        try {
            $process = [System.Diagnostics.Process]::GetProcessById($id)
            $null = $process.Handle
            # The list has whole microseconds, which are ten ticks.
            if ([Math]::Abs($process.StartTime.Ticks - $script:owned[$id].Ticks) -lt 10) { $process.Kill() }
        } catch { } finally { if ($process) { $process.Dispose(); $process = $null } }
    }
    $script:owned = @{}
}

while ($null -ne ($line = [Console]::In.ReadLine())) {
    $words = $line.Split(' ')
    try {
        switch ($words[0]) {
            'hello' { $script:folder = $line.Substring(6); $script:owned = @{}; $answer = 'true' }
            'shown' { $answer = if ([Verenu]::MainWindow([int]$words[1]) -ne [IntPtr]::Zero) { 'true' } else { 'false' } }
            'close' { [Verenu]::Close([Verenu]::MainWindow([int]$words[1])); $answer = 'true' }
            'processes' {
                $root = [int]$words[1]
                $rows = foreach ($one in Family $root $script:folder) {
                    $memory = [Verenu]::Memory([int]$one.ProcessId)
                    if ($null -eq $memory) { continue }
                    $kind = if ($one.CommandLine -match '--type=([\w-]+)') { " $($Matches[1])" } elseif ($one.Name -like 'msedgewebview2*') { ' browser' } else { '' }
                    $sub = if ($one.CommandLine -match '--utility-sub-type=([\w.]+)') { " $($Matches[1].Split('.')[-1])" } else { '' }
                    [ordered]@{
                        pid = [int]$one.ProcessId
                        name = if ([int]$one.ProcessId -eq $root) { 'Verenu' } else { "$($one.Name -replace '\.exe$', '')$kind$sub" }
                        bytes = $memory[0]
                        detail = [ordered]@{ privateWorkingSet = $memory[1]; workingSet = $memory[2]; commit = $memory[3] }
                    }
                }
                $answer = ConvertTo-Json -Compress -Depth 4 -InputObject @($rows)
            }
            'end' { End-Owned; $answer = 'true' }
            default { throw "Unknown question $line" }
        }
    } catch { $answer = ConvertTo-Json -Compress @{ error = "$_" } }
    [Console]::Out.WriteLine($answer)
    [Console]::Out.Flush()
}

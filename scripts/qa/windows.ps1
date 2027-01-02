# Runs the packaged app on Windows and takes pictures of it (#389). Called by
# scripts/qa/test.sh in the QA workflow; by hand, in PowerShell (5.1 or 7):
#
#   scripts\qa\windows.ps1 path\to\veta.exe
#
# Prints a line per check ("ok: ...", "FAILED: ...", "note: ...") and exits
# with a failure if one failed. Pictures go to dist\qa-windows-*.png, where
# the workflow picks them up; it can't judge them, look at them by hand. It
# uses the real mouse and keyboard: leave them alone while it runs.
# ASCII only: PowerShell 5.1 reads scripts without a mark as the old code page.
param([Parameter(Mandatory = $true)][string]$Exe)
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class Win {
    [StructLayout(LayoutKind.Sequential)]
    public struct Point { public int X, Y; }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DevMode {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
        public short SpecVersion, DriverVersion, Size, DriverExtra;
        public int Fields, PositionX, PositionY, Orientation, FixedOutput;
        public short Color, Duplex, YResolution, TTOption, Collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FormName;
        public short LogPixels;
        public int BitsPerPel, Width, Height, Flags, Frequency;
        public int IcmMethod, IcmIntent, MediaType, DitherType, Reserved1, Reserved2;
        public int PanningWidth, PanningHeight;
    }

    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(int flags, int x, int y, int data, IntPtr extra);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool repaint);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettingsW(string device, int mode, ref DevMode settings);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsW(ref DevMode settings, int flags);

    // Gives the screen another size, until the session ends.
    public static bool Resize(int width, int height) {
        DevMode mode = new DevMode();
        mode.Size = (short)Marshal.SizeOf(typeof(DevMode));
        if (!EnumDisplaySettingsW(null, -1, ref mode)) return false;
        mode.Width = width;
        mode.Height = height;
        mode.Fields = 0x80000 | 0x100000; // width and height
        return ChangeDisplaySettingsW(ref mode, 0) == 0;
    }

    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(150);
        mouse_event(2, 0, 0, 0, IntPtr.Zero);
        mouse_event(4, 0, 0, 0, IntPtr.Zero);
    }
}
'@

$script:failed = 0
function Ok($what) { Write-Output "ok: $what" }
function Note($what) { Write-Output "note: $what" }
function Fail($what) { Write-Output "FAILED: $what"; $script:failed = 1 }
function Check($what, [bool]$good) { if ($good) { Ok $what } else { Fail $what } }
# Whether $test becomes true within $seconds.
function Within([int]$seconds, [scriptblock]$test) {
    $until = (Get-Date).AddSeconds($seconds)
    while (-not (& $test)) {
        if ((Get-Date) -ge $until) { return $false }
        Start-Sleep -Milliseconds 500
    }
    return $true
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$Exe = (Resolve-Path $Exe).Path
$files = Join-Path $root 'tests/scenarios/files'
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$work = Join-Path ([IO.Path]::GetTempPath()) ('veta-qa-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
$log = Join-Path $work 'logs/veta.log'
New-Item -ItemType Directory $work | Out-Null
$env:VETA_CONFIG_DIR = $work
$env:VETA_INSTANCE_DIR = $work
$env:VETA_UPDATE_URL = 'file:///nonexistent'
$app = $null

# The lines of its log (the app keeps the file open).
function Log {
    if (-not (Test-Path $log)) { return }
    $stream = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite')
    try { $all = (New-Object IO.StreamReader($stream)).ReadToEnd() } finally { $stream.Dispose() }
    return $all -split "`n"
}
# How many of them hold $text.
function Logged($text) { return @(Log | Where-Object { $_.Contains($text) }).Count }
function Config($mode) {
    [IO.File]::WriteAllText((Join-Path $work 'config.toml'), "[appearance]`nmode = `"$mode`"`nlanguage = `"en-GB`"`n")
}
function Start-Veta($file) {
    $script:app = Start-Process -FilePath $Exe -ArgumentList ('"' + (Join-Path $files $file) + '"') -PassThru
}
function Window { $app.Refresh(); return $app.MainWindowHandle }
function Running { $app.Refresh(); return -not $app.HasExited }
# The screen place of a point of the window's contents.
function Place([int]$x, [int]$y) {
    $point = New-Object Win+Point
    $point.X = $x; $point.Y = $y
    [Win]::ClientToScreen((Window), [ref]$point) | Out-Null
    return $point
}
function Click([int]$x, [int]$y) {
    $at = Place $x $y
    [Win]::Click($at.X, $at.Y)
    Start-Sleep -Milliseconds 700
}
function Keys($keys) {
    [System.Windows.Forms.SendKeys]::SendWait($keys)
    Start-Sleep -Milliseconds 900
}
# A picture of part of the screen; of the whole of it without a place.
function Picture([int]$x = 0, [int]$y = 0, [int]$width = 0, [int]$height = 0) {
    if ($width -eq 0) {
        $screen = [System.Windows.Forms.SystemInformation]::PrimaryMonitorSize
        $width = $screen.Width; $height = $screen.Height
    }
    $bitmap = New-Object System.Drawing.Bitmap($width, $height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try { $graphics.CopyFromScreen($x, $y, 0, 0, $bitmap.Size) } finally { $graphics.Dispose() }
    return $bitmap
}
# How many colours some of its pixels have: one or two is an empty picture.
function Colours($bitmap) {
    $seen = @{}
    for ($x = 5; $x -lt $bitmap.Width; $x += 13) {
        for ($y = 5; $y -lt $bitmap.Height; $y += 7) { $seen[$bitmap.GetPixel($x, $y).ToArgb()] = 1 }
    }
    return $seen.Count
}
function Shot($name) {
    try {
        $bitmap = Picture
        $bitmap.Save((Join-Path $dist "qa-windows-$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        $bitmap.Dispose()
    } catch { Note "no picture $name ($($_.Exception.Message))" }
}
# The ribbon tab its log says was chosen last ("ribbon SelectTab(Rows)").
function Tab {
    $name = ''
    foreach ($line in (Log)) { if ($line -match 'ribbon SelectTab\((\w+)\)') { $name = $Matches[1] } }
    return $name
}
# Puts the window at the top left, in front.
function Front {
    [Win]::MoveWindow((Window), 0, 0, 1300, 840, $true) | Out-Null
    [Win]::SetForegroundWindow((Window)) | Out-Null
    Start-Sleep 1
    if ([Win]::GetForegroundWindow() -ne (Window)) {
        # Windows may refuse; a click on an empty part of the tabs' row doesn't ask.
        Click 700 15
    }
}

try {
    [Win]::SetProcessDPIAware() | Out-Null
    # The runner's screen is smaller than the app's window.
    if ($env:CI -and -not [Win]::Resize(1920, 1080)) { Note "the screen keeps its size" }
    $screen = [System.Windows.Forms.SystemInformation]::PrimaryMonitorSize
    Note "the screen is $($screen.Width)x$($screen.Height)"

    Config 'light'
    Start-Veta 'people.parquet'
    Check 'the app shows a window' (Within 60 { (Running) -and (Window) -ne [IntPtr]::Zero })
    if ((Running) -and (Window) -ne [IntPtr]::Zero) {
        Check 'it opens a file given when started' (Within 30 { (Logged 'opened a .parquet') -ge 1 })
        Front
        Start-Sleep 3
        Shot '01-started'
        $at = Place 0 0
        $bitmap = Picture $at.X $at.Y 1000 600
        Check 'the window is drawn' ((Colours $bitmap) -gt 8)
        $bitmap.Dispose()

        # A second start hands its file to the first (single instance).
        $second = Start-Process -FilePath $Exe -ArgumentList ('"' + (Join-Path $files 'nested.parquet') + '"') -PassThru
        Check 'a second start opens its file in the same window' ((Within 30 { (Logged 'opened a .parquet') -ge 2 }) -and $second.WaitForExit(10000))
        Front

        # Every tab of the ribbon. Where each is depends on the font, so click
        # along their row and keep a picture when the log names another one.
        $seen = @()
        for ($x = 30; $x -le 430; $x += 25) {
            Click $x 19
            $tab = Tab
            if ($tab -and $seen -notcontains $tab) {
                $seen += $tab
                $away = Place 600 700
                [Win]::SetCursorPos($away.X, $away.Y) | Out-Null
                Start-Sleep -Milliseconds 500
                Shot ('02-tab-{0}-{1}' -f $seen.Count, $tab.ToLower())
            }
        }
        Check "the ribbon's five tabs open ($($seen -join ', '))" ($seen.Count -eq 5)

        # The menu and a dialog, by keyboard, with the table in use.
        Click 200 260
        Keys '+{F10}'
        Shot '03-menu'
        Keys '{ESC}'
        $dialogs = Logged 'dialog '
        Keys '^+l'
        Shot '04-filter'
        Check 'Ctrl+Shift+L opens the filter' ((Logged 'dialog ') -gt $dialogs)
        Keys '{ESC}'
        Check 'it is still running' (Running)
    }
    if ((Running)) { $app.Kill(); $app.WaitForExit() }

    Config 'dark'
    Start-Veta 'sales.parquet'
    if (Within 60 { (Running) -and (Window) -ne [IntPtr]::Zero }) {
        Front
        Start-Sleep 3
        Shot '05-dark'
    } else { Fail 'the app shows no window in dark mode' }
    Check 'no errors in its log' ((Logged ' ERROR ') -eq 0)
} catch {
    Fail "the script stopped: $($_.Exception.Message) $($_.InvocationInfo.PositionMessage)"
    Shot '99-stopped'
} finally {
    if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
    Write-Output '== its log'
    if (Test-Path $log) { Get-Content $log } else { Note 'no log' }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
exit $script:failed

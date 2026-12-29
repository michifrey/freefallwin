# Screenshots of the Windows desktop app for the README, taken on a real
# Windows desktop (the CI runner's): the tray menu, the panel (Ask, a dry-run
# request on its card, Settings), and the companion that shows where
# Freefall acts.
#
#   powershell -File clients/windows-app/scripts/screenshots.ps1 -App <freefall-app.exe> -Parts <marker_parts.exe> -Out <dir>
#
# A brain must already listen on 127.0.0.1:8765 (the fake provider: the one
# request typed here runs in dry run, which never acts). The marker's real
# windows are left out of every screen capture on purpose (the model never
# sees them), so its pixels come from marker_parts.exe, the app's own drawing
# code, laid over a capture of the same spot.
param(
    [Parameter(Mandatory)] [string]$App,
    [Parameter(Mandatory)] [string]$Parts,
    [Parameter(Mandatory)] [string]$Out
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class W {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, string l);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int ht, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, IntPtr extra);
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int size);
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, System.Text.StringBuilder s, int n);
    // The first visible top-level window of class `cls` (menus keep a hidden one around).
    public static IntPtr Visible(string cls) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            var sb = new System.Text.StringBuilder(64);
            GetClassNameW(h, sb, 64);
            if (sb.ToString() == cls && IsWindowVisible(h)) { found = h; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static RECT Frame(IntPtr h) {
        RECT r;
        if (DwmGetWindowAttribute(h, 9, out r, Marshal.SizeOf(typeof(RECT))) != 0) GetWindowRect(h, out r);
        return r;
    }
}
'@
[void][W]::SetProcessDPIAware()
New-Item -ItemType Directory -Force -Path $Out | Out-Null

$WM_APP = 0x8000; $WM_TRAY = $WM_APP + 1; $WM_CLOSE = 0x0010; $WM_SETTEXT = 0x000C
$WM_CONTEXTMENU = 0x007B; $NIN_SELECT = 0x0400
$WM_KEYDOWN = 0x0100; $VK_DOWN = 0x28; $VK_RETURN = 0x0D

function Wait-Window([string]$cls, [string]$title, [int]$seconds = 20) {
    $until = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $until) {
        $h = if ($title) { [W]::FindWindowW($cls, $title) } else { [W]::Visible($cls) }
        if ($h -ne [IntPtr]::Zero) { return $h }
        Start-Sleep -Milliseconds 200
    }
    throw "no window $cls '$title'"
}

function Capture([int]$x, [int]$y, [int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap $w, $h, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($x, $y, 0, 0, (New-Object System.Drawing.Size $w, $h))
    $g.Dispose()
    return $bmp
}

function Save-Window([IntPtr]$h, [string]$name, [int]$pad = 0) {
    $r = [W]::Frame($h)
    $bmp = Capture ($r.L - $pad) ($r.T - $pad) ($r.R - $r.L + 2 * $pad) ($r.B - $r.T + 2 * $pad)
    $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    Write-Host "saved $name.png"
}

# A left click at ($x, $y) in the window, at 96 dpi; a negative $y counts from
# its bottom edge.
function Click-In([IntPtr]$h, [int]$x, [int]$y) {
    $r = [W]::Frame($h)
    $top = if ($y -lt 0) { $r.B + $y } else { $r.T + $y }
    [void][W]::SetCursorPos($r.L + $x, $top)
    Start-Sleep -Milliseconds 150
    [W]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
    [W]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 700
}

# Lay the marker parts in $dir over $bmp, whose top left is at ($ox, $oy) on screen.
function Add-Marker($bmp, [int]$ox, [int]$oy, [string]$dir) {
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    foreach ($line in Get-Content (Join-Path $dir 'parts.txt')) {
        $x, $y, $w, $h, $file = $line -split ' '
        $w = [int]$w; $h = [int]$h
        $bytes = [System.IO.File]::ReadAllBytes((Join-Path $dir $file))
        $part = New-Object System.Drawing.Bitmap $w, $h, ([System.Drawing.Imaging.PixelFormat]::Format32bppPArgb)
        $rect = New-Object System.Drawing.Rectangle 0, 0, $w, $h
        $data = $part.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::WriteOnly, $part.PixelFormat)
        for ($row = 0; $row -lt $h; $row++) {
            [System.Runtime.InteropServices.Marshal]::Copy($bytes, $row * $w * 4, [IntPtr]($data.Scan0.ToInt64() + $row * $data.Stride), $w * 4)
        }
        $part.UnlockBits($data)
        $g.DrawImage($part, [int]$x - $ox, [int]$y - $oy, $w, $h)
        $part.Dispose()
    }
    $g.Dispose()
}

# The app, with fresh settings of its own (dry run, nothing saved elsewhere).
$appData = Join-Path $Out 'profile'
New-Item -ItemType Directory -Force -Path $appData | Out-Null
$env:APPDATA = $appData; $env:LOCALAPPDATA = $appData
$proc = Start-Process -FilePath $App -PassThru
try {
    $main = Wait-Window 'FreefallApp' 'Freefall'
    Start-Sleep -Seconds 4   # the brain check and its notification

    # The tray menu, opened as a right click on the icon does.
    $at = 600 + (500 -shl 16)
    [void][W]::PostMessageW($main, $WM_TRAY, [IntPtr]$at, [IntPtr]$WM_CONTEXTMENU)
    $menu = Wait-Window '#32768' ''
    Start-Sleep -Milliseconds 800
    Save-Window $menu 'tray-menu'

    # Settings, chosen in that menu: the eighth item (Ask, Live, four modes,
    # the marker, Settings), keyed in as the menu's own loop reads them.
    for ($i = 0; $i -lt 8; $i++) {
        [void][W]::PostMessageW($menu, $WM_KEYDOWN, [IntPtr]$VK_DOWN, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 150
    }
    [void][W]::PostMessageW($menu, $WM_KEYDOWN, [IntPtr]$VK_RETURN, [IntPtr]::Zero)
    # The panel (WebView2) opens on its Settings view; the plain form only
    # when WebView2 is missing.
    $panel = Wait-Window 'FreefallPanel' ''
    [void][W]::SetForegroundWindow($panel)
    Start-Sleep -Milliseconds 1500
    Save-Window $panel 'settings'
    Click-In $panel 180 70    # the General tab
    Save-Window $panel 'settings-general'
    Click-In $panel 290 70    # the Safety tab
    Save-Window $panel 'settings-safety'
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')   # back to the main view
    Start-Sleep -Milliseconds 300
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')   # and away
    Start-Sleep -Milliseconds 700

    # The panel as a left click on the icon opens it, with a request typed in.
    [void][W]::PostMessageW($main, $WM_TRAY, [IntPtr]$at, [IntPtr]$NIN_SELECT)
    $panel = Wait-Window 'FreefallPanel' ''
    [void][W]::SetForegroundWindow($panel)
    Start-Sleep -Milliseconds 1000
    [System.Windows.Forms.SendKeys]::SendWait('Add coffee to my list')
    Start-Sleep -Milliseconds 600
    Save-Window $panel 'panel'

    # Sent: a dry run with the fake brain, its steps on the panel's card.
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
    Start-Sleep -Seconds 6
    $panel = Wait-Window 'FreefallPanel' '' 2
    Save-Window $panel 'panel-task'

    # History, opened with the link at the bottom of the panel, and the
    # request that just ran.
    Click-In $panel 262 -21
    Click-In $panel 150 134
    Save-Window $panel 'history'
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Start-Sleep -Milliseconds 300
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Start-Sleep -Milliseconds 500

    # The companion over a small window of this script's own, on the button
    # Freefall is about to press: dry run (would click), then acting.
    $f = New-Object System.Windows.Forms.Form
    $f.Text = 'Shopping list'; $f.StartPosition = 'Manual'; $f.TopMost = $true
    $f.Location = New-Object System.Drawing.Point 160, 100
    $f.ClientSize = New-Object System.Drawing.Size 640, 240
    $f.Font = New-Object System.Drawing.Font 'Segoe UI', 10
    $list = New-Object System.Windows.Forms.ListBox
    $list.Location = New-Object System.Drawing.Point 16, 16; $list.Size = New-Object System.Drawing.Size 300, 208
    [void]$list.Items.AddRange(@('Milk', 'Bread', 'Apples'))
    $item = New-Object System.Windows.Forms.TextBox
    $item.Location = New-Object System.Drawing.Point 332, 16; $item.Width = 172; $item.Text = 'Coffee'
    $add = New-Object System.Windows.Forms.Button
    $add.Text = 'Add to list'
    $add.Location = New-Object System.Drawing.Point 332, 52; $add.Size = New-Object System.Drawing.Size 172, 34
    $f.Controls.AddRange(@($list, $item, $add))
    $f.Show()
    [void][W]::SetCursorPos(5, 5)
    for ($i = 0; $i -lt 20; $i++) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 }
    $centre = $add.PointToScreen((New-Object System.Drawing.Point ([int]($add.Width / 2)), ([int]($add.Height / 2))))
    $r = [W]::Frame($f.Handle)
    foreach ($kind in @('dry', 'act', 'guide')) {
        $dir = Join-Path $Out "marker-$kind"
        $partArgs = @($dir, $centre.X, $centre.Y)
        if ($kind -eq 'act') { $partArgs += '--act' }
        if ($kind -eq 'guide') { $partArgs += @('--guide', ($add.Width + 14), ($add.Height + 14)) }
        & $Parts @partArgs
        if ($LASTEXITCODE -ne 0) { throw "marker_parts failed" }
        [System.Windows.Forms.Application]::DoEvents()
        $bmp = Capture $r.L $r.T ($r.R - $r.L) ($r.B - $r.T)
        Add-Marker $bmp $r.L $r.T $dir
        $bmp.Save((Join-Path $Out "marker-$kind.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
        Write-Host "saved marker-$kind.png"
    }
    $f.Close()
}
finally {
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
}

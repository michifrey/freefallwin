# Screenshots of the Windows desktop app for the README, taken on a real
# Windows desktop (the CI runner's): the tray menu, Settings, Ask, and the
# marker that shows where Freefall acts.
#
#   powershell -File clients/windows-app/scripts/screenshots.ps1 -App <freefall-app.exe> -Parts <marker_parts.exe> -Out <dir>
#
# A brain must already listen on 127.0.0.1:8765 (any provider; the app only
# shows its menus and forms here, it runs no request). The marker's real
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
$WM_CONTEXTMENU = 0x007B; $NIN_SELECT = 0x0400; $ID_ASK_TEXT = 101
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

    # Settings, chosen in that menu: the sixth item (Ask, three modes, the
    # marker, Settings), keyed in as the menu's own loop reads them.
    for ($i = 0; $i -lt 6; $i++) {
        [void][W]::PostMessageW($menu, $WM_KEYDOWN, [IntPtr]$VK_DOWN, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 150
    }
    [void][W]::PostMessageW($menu, $WM_KEYDOWN, [IntPtr]$VK_RETURN, [IntPtr]::Zero)
    $form = Wait-Window 'FreefallForm' 'Freefall Settings'
    [void][W]::SetWindowPos($form, [IntPtr]::Zero, 120, 80, 0, 0, 0x0015)  # NOSIZE | NOZORDER | NOACTIVATE
    [void][W]::SetForegroundWindow($form)
    Start-Sleep -Milliseconds 800
    $c = New-Object W+RECT; [void][W]::GetClientRect($form, [ref]$c)
    Write-Host "settings client area: $($c.R) x $($c.B) (want 480 x 446 at 96 dpi)"
    Save-Window $form 'settings'
    [void][W]::PostMessageW($form, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 500

    # Ask, as a left click on the icon opens it, with a request typed in
    # (closed, never sent).
    [void][W]::PostMessageW($main, $WM_TRAY, [IntPtr]$at, [IntPtr]$NIN_SELECT)
    $form = Wait-Window 'FreefallForm' 'Ask Freefall'
    [void][W]::SetWindowPos($form, [IntPtr]::Zero, 120, 80, 0, 0, 0x0015)  # NOSIZE | NOZORDER | NOACTIVATE
    [void][W]::SendMessageW([W]::GetDlgItem($form, $ID_ASK_TEXT), $WM_SETTEXT, [IntPtr]::Zero, 'Add coffee to my shopping list')
    [void][W]::SetForegroundWindow($form)
    Start-Sleep -Milliseconds 800
    Save-Window $form 'ask'
    [void][W]::PostMessageW($form, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 500

    # The marker over a small window of this script's own, on the button
    # Freefall is about to press: dry run (would click), then acting.
    $f = New-Object System.Windows.Forms.Form
    $f.Text = 'Shopping list'; $f.StartPosition = 'Manual'; $f.TopMost = $true
    $f.Location = New-Object System.Drawing.Point 160, 100
    $f.ClientSize = New-Object System.Drawing.Size 520, 240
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
    foreach ($kind in @('dry', 'act')) {
        $dir = Join-Path $Out "marker-$kind"
        $partArgs = @($dir, $centre.X, $centre.Y)
        if ($kind -eq 'act') { $partArgs += '--act' }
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

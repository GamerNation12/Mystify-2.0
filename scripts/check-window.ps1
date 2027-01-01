# Uses the window of the app like a person does, with the mouse, and measures how long it takes to start
# and how much memory it needs. Wants a screen. Pictures go into the folder, small ones into the log.
param([string]$Exe, [string]$Folder)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public struct Box { public int Left, Top, Right, Bottom; }
public static class Win {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out Box b);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr w);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint m, IntPtr a, IntPtr b);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][Win]::SetProcessDPIAware()
$failed = 0
function Test([string]$What, [bool]$Good) { Write-Host "$(if ($Good) { 'ok    ' } else { 'FAILED' }) $What"; if (-not $Good) { $script:failed++ } }
function Window { [Win]::FindWindow('MystifyWindow', [NullString]::Value) }
function Box { $b = New-Object Box; [void][Win]::GetWindowRect((Window), [ref]$b); $b }
function Move-To($X, $Y) { [void][Win]::SetCursorPos($X, $Y); Start-Sleep -Milliseconds 60 }
function Click($X, $Y) { Move-To $X $Y; [Win]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [Win]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep 1 }
# Counted from the right: 1 closes, 2 maximizes, 3 minimizes. Windows keeps invisible edges of 8 pixels at the sides.
function Click-Button([int]$Number) { $b = Box; $edge = 8; $top = if ([Win]::IsZoomed((Window))) { 8 } else { 0 }; Click ($b.Right - $edge - 46 * $Number + 23) ($b.Top + $top + 16) }
function Drag($X, $Y, $DX, $DY) {
  Move-To $X $Y; [Win]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 200
  foreach ($i in 1..10) { Move-To ([int]($X + $DX * $i / 10)) ([int]($Y + $DY * $i / 10)) }
  [Win]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep 1
}
function Picture([string]$Name) {
  $b = Box; $size = New-Object Drawing.Size ($b.Right - $b.Left), ($b.Bottom - $b.Top)
  $large = New-Object Drawing.Bitmap $size.Width, $size.Height
  $g = [Drawing.Graphics]::FromImage($large); $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $size); $g.Dispose()
  $large.Save("$Folder/$Name.png")
  $small = New-Object Drawing.Bitmap $large, 800, ([int](800 * $size.Height / $size.Width))
  $small.Save("$Folder/small.jpg", [Drawing.Imaging.ImageFormat]::Jpeg)
  Write-Host "PICTURE $Name $([Convert]::ToBase64String([IO.File]::ReadAllBytes("$Folder/small.jpg")))"
  Remove-Item "$Folder/small.jpg"
}
function Memory { $all = Get-Process Mystify, msedgewebview2 -ErrorAction SilentlyContinue; "$([int](($all | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB)) MB in $(@($all).Count) processes" }
function Wait-Log([string]$For, [int]$Seconds = 60) {
  foreach ($i in 1..($Seconds * 5)) { $line = if (Test-Path $log) { Select-String -Path $log -Pattern $For | Select-Object -First 1 }; if ($line) { return $line.Line }; Start-Sleep -Milliseconds 200 }
}
# The log of the start before would answer too early.
function Start-App { Remove-Item $log -ErrorAction SilentlyContinue; Start-Process $Exe -PassThru }
function Quit($App) { [void][Win]::PostMessage((Window), 0x111, [IntPtr]5, [IntPtr]::Zero); $App.WaitForExit(15000) }

$env:LOCALAPPDATA = "$Folder/person"
$home_ = New-Item -ItemType Directory -Force "$env:LOCALAPPDATA/Mystify Client"
$log = "$home_/mystify.log"
Set-Content "$home_/window.txt" '40 30 1000 650 0'

$app = Start-App
foreach ($i in 1..50) { if ((Window) -ne [IntPtr]::Zero) { break }; Start-Sleep -Milliseconds 100 }
Start-Sleep -Milliseconds 400; Picture 'loading'
$ready = Wait-Log 'ready after'
Test "the page shows up: first start, $ready" ([bool]$ready)
Start-Sleep 5; Write-Host "memory: $(Memory)"; Picture 'window'
[void][Win]::SetForegroundWindow((Window))

$a = Box; Drag ($a.Left + 22) ($a.Top + 44) 40 50; $b = Box
Test "the bar moves the window ($($b.Left - $a.Left), $($b.Top - $a.Top))" ([Math]::Abs($b.Left - $a.Left - 40) -lt 9 -and [Math]::Abs($b.Top - $a.Top - 50) -lt 9)
$a = Box; Drag ($a.Left + 300) ($a.Top + 2) 0 30; $b = Box
Test "the edge above changes the size ($($b.Top - $a.Top), $($b.Bottom - $a.Bottom))" ([Math]::Abs($b.Top - $a.Top - 30) -lt 9 -and $b.Bottom -eq $a.Bottom)
Click-Button 2; Test 'the window gets maximized' ([Win]::IsZoomed((Window))); Picture 'maximized'
Click-Button 2; Test 'and small again' (-not [Win]::IsZoomed((Window)))
Click-Button 1; Test 'closing hides it, and the app goes on' (-not [Win]::IsWindowVisible((Window)) -and -not $app.HasExited)
Start-Sleep 10; Write-Host "memory while hidden: $(Memory)"
$second = Start-Process $Exe -PassThru; [void]$second.WaitForExit(10000); Start-Sleep 1
Test 'a second start brings it back' ($second.HasExited -and [Win]::IsWindowVisible((Window)))
Test 'it quits' (Quit $app)

$app = Start-App
$ready = Wait-Log 'ready after'; Test "second start, $ready" ([bool]$ready); Start-Sleep 1
$b = Box; Test 'the window is where it was' ([Math]::Abs($b.Left - $a.Left) -lt 9)
# Spotify's page to sign in, and the way back from it.
$b = Box; Click ($b.Right - 8 - 196) ($b.Top + 32); Start-Sleep 7; Picture 'login'; Test 'the page to sign in opens' ([bool](Wait-Log 'opens accounts.spotify.com' 1))
$b = Box; Click ($b.Left + 8 + 23) ($b.Top + 16); Start-Sleep 7; Picture 'back'; Test 'the arrow leads back' ((Select-String -Path $log -Pattern '^opens ' | Select-Object -Last 1).Line -eq 'opens open.spotify.com')
Test 'it quits again' (Quit $app)

# Spotify's address leads nowhere for a moment. Only on a machine that is thrown away afterwards.
if ($env:CI) {
  $hosts = "$env:SystemRoot/System32/drivers/etc/hosts"; $before = Get-Content $hosts -Raw
  Add-Content $hosts "`n127.0.0.1 open.spotify.com`n::1 open.spotify.com"; ipconfig /flushdns | Out-Null
  $app = Start-App
  Test 'without a connection it says so' ([bool](Wait-Log 'could not be opened' 40)); Start-Sleep 1; Picture 'offline'
  Set-Content $hosts $before; ipconfig /flushdns | Out-Null
  $b = Box; Click ([int](($b.Left + $b.Right) / 2)) ([int](($b.Top + $b.Bottom) / 2))
  Test 'and a click tries again' ([bool](Wait-Log 'ready after' 40))
  Test 'it quits at last' (Quit $app)
}
Get-Content $log
exit $failed

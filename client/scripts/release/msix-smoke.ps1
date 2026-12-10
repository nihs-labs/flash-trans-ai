# SPEC-057 AC-057-19..26: kiểm gói .msix trên runner Windows (admin) — ký BẢN SAO bằng chứng chỉ tự ký dùng một lần,
# cài, chạy trong ngữ cảnh gói, cấp loopback, sidecar đọc model trong sandbox, llama-server --version, gỡ, WACK.
# KHÔNG đưa gì vào artifact: chứng chỉ, .pfx và bản sao đã ký chỉ nằm trong $Work (ngoài client/dist).
# Chạy từ thư mục client/: pwsh scripts/release/msix-smoke.ps1 -Msix … (xem public-workflows/release.yml).
param(
  [Parameter(Mandatory)][string]$Msix,         # gói chưa ký cần kiểm
  [Parameter(Mandatory)][string]$MsixVersion,  # X.Y.Z.0 trong manifest
  [Parameter(Mandatory)][string]$Identity,     # src-tauri/windows/store/identity.json
  [Parameter(Mandatory)][string]$NsisDir,      # cây NSIS đã cài im lặng (AC-057-05)
  [Parameter(Mandatory)][string]$Fixture,      # GGUF nhỏ (AC-057-23)
  [Parameter(Mandatory)][string]$ReportDir,    # nơi để báo cáo WACK (vào artifact)
  [Parameter(Mandatory)][string]$Version,      # phiên bản app (semver) dùng cho tệp kết quả --self-check
  [string]$Work = (Join-Path $env:RUNNER_TEMP 'msix-test')
)
$ErrorActionPreference = 'Stop'
# PowerShell 7 cannot load the Appx module natively on the runner; load it through Windows PowerShell (objects
# come back deserialized, so only plain string properties are used below).
if ($PSVersionTable.PSEdition -eq 'Core') { Import-Module Appx -UseWindowsPowerShell -WarningAction SilentlyContinue }
$ident = Get-Content -Raw -Path $Identity | ConvertFrom-Json
$summary = $env:GITHUB_STEP_SUMMARY
function Say([string]$m) { Write-Host $m; if ($summary) { Add-Content -Path $summary -Value $m } }
# Full text to the log; only the first line is thrown (the error view of pwsh repeats it line by line).
function Fail([string]$m) { Write-Host $m; Write-Host "::error::$(($m -split "`n")[0])"; throw (($m -split "`n")[0]) }

New-Item -ItemType Directory -Force -Path $Work, $ReportDir | Out-Null
$cert = $null
$testSigned = Join-Path $Work (([IO.Path]::GetFileNameWithoutExtension($Msix)) + '-testsigned.msix')
$pfx = Join-Path $Work 'test-signing.pfx'
$sdkBin = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Directory -ErrorAction SilentlyContinue |
  Where-Object { $_.Name -match '^10\.\d+\.\d+\.\d+$' } | Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
function Sdk([string]$name) {
  if (-not $sdkBin) { Fail "không thấy Windows SDK (Windows Kits\10\bin)" }
  $p = Join-Path $sdkBin.FullName "x64\$name"
  if (-not (Test-Path $p)) { Fail "không thấy $p" }
  return $p
}

# --- kích hoạt app trong ngữ cảnh gói (IApplicationActivationManager; có PID trả về) -------------------------
# Chọn lúc code (AC-057-21): Invoke-CommandInDesktopPackage không trả mã thoát và cần quyền / chế độ phụ thuộc máy,
# nên dùng kích hoạt COM; kết quả đáng tin nhất là tệp kết quả của app, mã thoát chỉ ghi thêm khi đọc kịp.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
[ComImport, Guid("2e941141-7f97-4756-ba1d-9decde894a3d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IApplicationActivationManager {
  int ActivateApplication([In, MarshalAs(UnmanagedType.LPWStr)] string appUserModelId,
                          [In, MarshalAs(UnmanagedType.LPWStr)] string arguments, [In] int options, [Out] out uint processId);
  int ActivateForFile([In, MarshalAs(UnmanagedType.LPWStr)] string appUserModelId, IntPtr itemArray,
                      [In, MarshalAs(UnmanagedType.LPWStr)] string verb, [Out] out uint processId);
  int ActivateForProtocol([In, MarshalAs(UnmanagedType.LPWStr)] string appUserModelId, IntPtr itemArray, [Out] out uint processId);
}
[ComImport, Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C")] class ApplicationActivationManager {}
public static class PackageActivator {
  public static uint Run(string aumid, string args) {
    var m = (IApplicationActivationManager)new ApplicationActivationManager();
    uint pid;
    int hr = m.ActivateApplication(aumid, args, 0, out pid);
    if (hr != 0) Marshal.ThrowExceptionForHR(hr);
    return pid;
  }
}
'@

function Invoke-InPackage([string]$aumid, [string]$arguments, [string]$resultFile, [int]$timeoutSec) {
  if ($resultFile -and (Test-Path $resultFile)) { Remove-Item -Force $resultFile }
  $appPid = [PackageActivator]::Run($aumid, $arguments)
  $proc = $null
  # Keep the handle now: a Process from GetProcessById that exits before its handle is opened has no ExitCode.
  try { $proc = [Diagnostics.Process]::GetProcessById([int]$appPid); $null = $proc.Handle } catch { $proc = $null }
  $deadline = (Get-Date).AddSeconds($timeoutSec)
  if ($proc) {
    if (-not $proc.WaitForExit($timeoutSec * 1000)) { try { $proc.Kill() } catch { }; Fail "quá $timeoutSec s: $arguments" }
    $code = $null
    try { $code = $proc.ExitCode } catch { }
    # No exit code (process already gone): the result file below decides.
    if ($null -ne $code -and $code -ne 0) {
      # Show what the app wrote (the sidecar check explains its failure there).
      $why = ''
      if ($resultFile -and (Test-Path $resultFile)) { $why = "`n" + (Get-Content -Raw -Path $resultFile) }
      Fail "thoát $code (≠ 0): $arguments$why"
    }
  }
  while ($resultFile -and -not (Test-Path $resultFile) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
  if ($resultFile -and -not (Test-Path $resultFile)) { Fail "không có tệp kết quả sau $timeoutSec s: $arguments" }
  if ($resultFile) { return (Get-Content -Raw -Path $resultFile) }
  return ''
}

try {
  # --- AC-057-05 / 06 / 07: nội dung gói = cây NSIS (sha256), luật inspect, kích thước -----------------------
  $unpack = Join-Path $Work 'unpacked'
  if (Test-Path $unpack) { Remove-Item -Recurse -Force $unpack }
  & (Sdk 'makeappx.exe') unpack /o /p $Msix /d $unpack | Out-Null
  if ($LASTEXITCODE -ne 0) { Fail 'makeappx unpack lỗi' }
  node scripts/release/make-msix.mjs --compare $NsisDir $unpack
  if ($LASTEXITCODE -ne 0) { Fail 'AC-057-05: nội dung gói khác cây NSIS' }
  node scripts/release/inspect-bundle.mjs windows-msix $unpack --installer $Msix
  if ($LASTEXITCODE -ne 0) { Fail 'AC-057-06/07: inspect-bundle windows-msix lỗi' }
  Say '- AC-057-05..07: nội dung = cây NSIS (sha256), inspect, kích thước: đạt'

  # --- AC-057-19: chứng chỉ tự ký dùng một lần, subject = publisher, EKU Code Signing, hạn ≤ 1 ngày ----------
  $pwd1 = [Guid]::NewGuid().ToString('N')
  $cert = New-SelfSignedCertificate -Type Custom -Subject $ident.publisher -KeyUsage DigitalSignature `
    -FriendlyName 'FlashTransAI one-time test signing' -CertStoreLocation 'Cert:\CurrentUser\My' `
    -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}') -NotAfter (Get-Date).AddHours(12)
  if ($cert.Subject -ne $ident.publisher) { Fail "subject chứng chỉ $($cert.Subject) ≠ publisher $($ident.publisher)" }
  Export-PfxCertificate -Cert $cert -FilePath $pfx -Password (ConvertTo-SecureString $pwd1 -AsPlainText -Force) | Out-Null
  $cer = Join-Path $Work 'test-signing.cer'
  Export-Certificate -Cert $cert -FilePath $cer | Out-Null
  Import-Certificate -FilePath $cer -CertStoreLocation 'Cert:\LocalMachine\TrustedPeople' | Out-Null
  Copy-Item -Force $Msix $testSigned
  & (Sdk 'signtool.exe') sign /fd SHA256 /f $pfx /p $pwd1 $testSigned
  if ($LASTEXITCODE -ne 0) { Fail 'signtool lỗi' }
  Say '- AC-057-19: chứng chỉ thử (subject = publisher) ký bản sao *-testsigned.msix: đạt'

  # --- AC-057-20: cài ------------------------------------------------------------------------------------
  Add-AppxPackage -Path $testSigned
  $pkg = Get-AppxPackage -Name $ident.name
  if (-not $pkg) { Fail "Get-AppxPackage $($ident.name) rỗng sau khi cài" }
  if ($pkg.Publisher -ne $ident.publisher) { Fail "Publisher $($pkg.Publisher)" }
  if ($pkg.PackageFullName -notlike "*_$($MsixVersion)_*") { Fail "Version trong $($pkg.PackageFullName) ≠ $MsixVersion" }
  Say "- AC-057-20: Add-AppxPackage, Name/Publisher/Version đúng ($($pkg.PackageFullName))"
  $aumid = "$($pkg.PackageFamilyName)!FlashTransAI"
  # Tiến trình được kích hoạt đọc môi trường của người dùng, không phải của bước này: đặt CI (người dùng) để
  # cho phép profile thử `FlashTransAI.Sidecar.Test` ở bản release (main.rs); gỡ ở khối finally.
  [Environment]::SetEnvironmentVariable('CI', 'true', 'User')

  # --- AC-057-21: --self-check trong ngữ cảnh gói ----------------------------------------------------------
  $sc = Join-Path $Work 'self-check.txt'
  $out = Invoke-InPackage $aumid "--self-check `"$sc`"" $sc 30
  $lines = $out -split "`r?`n" | Where-Object { $_ }
  if ($lines[0] -notlike "FlashTransAI $Version *") { Fail "self-check dòng 1: $($lines[0])" }
  if ($lines[1] -ne 'distribution=store') { Fail "self-check dòng 2: $($lines[1]) (cần distribution=store)" }
  Say "- AC-057-21: --self-check trong gói: $($lines[0]); $($lines[1])"

  # --- AC-057-22: cấp loopback cho profile thử từ app đóng gói (allowElevation; runner là admin) -------------
  $sbProfile = 'FlashTransAI.Sidecar.Test'
  $gr = Join-Path $Work 'grant.txt'
  $g = Invoke-InPackage $aumid "--grant-sidecar-loopback --profile $sbProfile --result `"$gr`"" $gr 60
  if ($g.Trim() -ne 'ok') { Fail "cấp loopback lỗi: $g" }

  # --- AC-057-23: sidecar đọc model trong sandbox (dữ liệu app qua ảo hoá) ---------------------------------
  $sr = Join-Path $Work 'sidecar.txt'
  $fx = Join-Path $Work 'fixture.gguf'
  Copy-Item -Force $Fixture $fx
  $s = Invoke-InPackage $aumid "--self-check sidecar `"$fx`" `"$sr`" --profile $sbProfile" $sr 45
  Say '```'; Say $s; Say '```'
  if ($s -notmatch '(?m)^loopback_exempt=true') { Fail 'AC-057-22: profile thử không có miễn trừ loopback' }
  Say '- AC-057-22: miễn trừ loopback tạo được từ app đóng gói có allowElevation: đạt'
  if ($s -notmatch '(?m)^sandbox=windows_appcontainer') { Fail "AC-057-23: sandbox không hoạt động:`n$s" }
  if ($s -notmatch '(?m)^model_read=true') { Fail "AC-057-23: llama-server không đọc được model:`n$s" }
  Say '- AC-057-23: sidecar trong AppContainer đọc được GGUF ở <app_data>/models: đạt'

  # --- AC-057-24: llama-server --version từ thư mục cài của gói --------------------------------------------
  # Files under WindowsApps cannot be started from outside the package (access denied, seen on the runner), so the
  # command runs in the package context; a small PowerShell writes the exit code to a file we can read.
  $llama = Join-Path $pkg.InstallLocation 'llama-server.exe'
  $vOut = Join-Path $Work 'llama-version.out'
  $vCode = Join-Path $Work 'llama-version.code'
  Remove-Item -Force $vOut, $vCode -ErrorAction SilentlyContinue
  $inner = "`$t = [Diagnostics.Stopwatch]::StartNew(); & '$llama' --version *> '$vOut'; " +
           "Set-Content -Path '$vCode' -Value ""`$LASTEXITCODE `$([int]`$t.Elapsed.TotalMilliseconds)"""
  Invoke-CommandInDesktopPackage -PackageFamilyName $pkg.PackageFamilyName -AppId 'FlashTransAI' `
    -Command 'powershell.exe' -Args "-NoProfile -NonInteractive -Command $inner"
  $deadline = (Get-Date).AddSeconds(40)
  while (-not (Test-Path $vCode) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
  if (-not (Test-Path $vCode)) { Fail 'AC-057-24: llama-server --version không xong (không có tệp mã thoát)' }
  $code, $ms = (Get-Content -Raw -Path $vCode).Trim() -split ' '
  if ($code -ne '0') { Fail "llama-server --version thoát $code`n$(Get-Content -Raw -Path $vOut -ErrorAction SilentlyContinue)" }
  if ([int]$ms -gt 10000) { Fail "llama-server --version mất $ms ms (> 10 s)" }
  Say "- AC-057-24: llama-server --version từ InstallLocation (ngữ cảnh gói, $ms ms): đạt"

  # --- AC-057-25: gỡ -------------------------------------------------------------------------------------
  Remove-AppxPackage -Package $pkg.PackageFullName
  if (Get-AppxPackage -Name $ident.name) { Fail 'Get-AppxPackage còn thấy gói sau khi gỡ' }
  Say '- AC-057-25: Remove-AppxPackage, gói đã gỡ: đạt'

  # --- AC-057-26: WACK nếu có appcert.exe (không có ⇒ không đỏ) ---------------------------------------------
  $appcert = "${env:ProgramFiles(x86)}\Windows Kits\10\App Certification Kit\appcert.exe"
  if (Test-Path $appcert) {
    $report = Join-Path $ReportDir 'wack-report.xml'
    & $appcert test -appxpackagepath $testSigned -reportoutputpath $report | Out-Null
    node scripts/release/wack.mjs $report | ForEach-Object { Say "  $_" }
    if ($LASTEXITCODE -ne 0) { Fail 'AC-057-26: WACK FAIL (xem báo cáo trong artifact)' }
  } else {
    node scripts/release/wack.mjs --missing | ForEach-Object { Say "- $_" }
  }
}
finally {
  [Environment]::SetEnvironmentVariable('CI', $null, 'User')
  if ($cert) {
    Remove-Item -Force -ErrorAction SilentlyContinue "Cert:\LocalMachine\TrustedPeople\$($cert.Thumbprint)", "Cert:\CurrentUser\My\$($cert.Thumbprint)"
  }
  Remove-Item -Force -ErrorAction SilentlyContinue $pfx, $testSigned
}

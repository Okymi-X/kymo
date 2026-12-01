# Run once as Administrator on a Windows virtual machine, before exporting it for a lab host.
# It lets the lab host put each player's flags into the machine over WinRM, logging in with NTLM
# (the account's password or NT hash).
#
#   .\enable-winrm.ps1          WinRM over HTTPS on port 5986, with a self-signed certificate.
#                               Encrypted. Use  "https": true  in the manifest's inject block.
#   .\enable-winrm.ps1 -Plain   WinRM over HTTP on port 5985, unencrypted. Only acceptable because
#                               the machine sits on a private lab network no player reaches before
#                               it is ready. Leave  "https"  out of the manifest.
#
# The certificate is made once, here, so every machine started from the exported image shares it;
# the lab host accepts it as it is, the way it accepts a first SSH host key.
param([switch]$Plain)
#Requires -RunAsAdministrator
$ErrorActionPreference = 'Stop'

Enable-PSRemoting -Force -SkipNetworkProfileCheck
Set-Item WSMan:\localhost\Service\Auth\Negotiate -Value $true
Set-Item WSMan:\localhost\Service\Auth\Basic -Value $false

if ($Plain) {
    Set-Item WSMan:\localhost\Service\AllowUnencrypted -Value $true
    $port = 5985
} else {
    Set-Item WSMan:\localhost\Service\AllowUnencrypted -Value $false
    $cert = New-SelfSignedCertificate -DnsName 'winrm-lab' -CertStoreLocation Cert:\LocalMachine\My `
        -NotAfter (Get-Date).AddYears(10)
    Get-ChildItem WSMan:\localhost\Listener |
        Where-Object { $_.Keys -contains 'Transport=HTTPS' } |
        Remove-Item -Recurse -Force
    New-Item -Path WSMan:\localhost\Listener -Transport HTTPS -Address * `
        -CertificateThumbPrint $cert.Thumbprint -Force | Out-Null
    $port = 5986
}

Set-Service WinRM -StartupType Automatic
Restart-Service WinRM
New-NetFirewallRule -DisplayName "WinRM lab host $port" -Direction Inbound -Protocol TCP `
    -LocalPort $port -Action Allow -ErrorAction SilentlyContinue | Out-Null
if ($Plain) { Write-Host 'WinRM is ready: NTLM over HTTP on port 5985 (unencrypted).' }
else { Write-Host 'WinRM is ready: NTLM over HTTPS on port 5986.' }

$global:NexPrompt = $function:prompt
function global:prompt {
  $worked = $?
  $code = $global:LASTEXITCODE
  # Only programs set a code, and it stays after them. An unchanged one may be from an earlier command,
  # so the failure is then reported without a code.
  $result = if ($worked) { 0 } elseif ($code -and $code -ne $global:NexCode) { $code } else { -1 }
  $global:NexCode = $code
  $report = "$([char]27)]133;D;$result$([char]7)"
  if ($PWD.Provider.Name -eq 'FileSystem' -and $PWD.ProviderPath -match '^[A-Za-z]:|^/') {
    $folder = $PWD.ProviderPath.Replace('\', '/').Replace('%', '%25').TrimStart('/')
    $report += "$([char]27)]7;file:///$folder$([char]7)"
  }
  # Prompts such as Oh My Posh show the result too, so it is put back for them.
  if (-not $worked) { Write-Error 'failed' -ErrorAction Ignore }
  $text = & $global:NexPrompt
  $global:LASTEXITCODE = $code
  $report + ($text -join '')
}

# Talks to the media session Windows keeps for one app, as the volume panel and media keys do.
# Only touches a session whose title matches, so other players are left alone.
param([string]$Title, [string]$Do = 'read')
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
  $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and
  $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
function Wait-Result($operation, $type) {
  $task = $asTask.MakeGenericMethod($type).Invoke($null, @($operation))
  $task.Wait(5000) | Out-Null
  $task.Result
}
$kind = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
$manager = Wait-Result ($kind::RequestAsync()) $kind
foreach ($session in $manager.GetSessions()) {
  $about = Wait-Result ($session.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties, Windows.Media.Control, ContentType = WindowsRuntime])
  if ($about.Title -ne $Title) { continue }
  if ($Do -eq 'next') { Wait-Result ($session.TrySkipNextAsync()) ([bool]) | Out-Null }
  if ($Do -eq 'toggle') { Wait-Result ($session.TryTogglePlayPauseAsync()) ([bool]) | Out-Null }
  @{ title = $about.Title; artist = $about.Artist; album = $about.AlbumTitle
     status = "$($session.GetPlaybackInfo().PlaybackStatus)"; cover = $null -ne $about.Thumbnail
     seconds = $session.GetTimelineProperties().EndTime.TotalSeconds } | ConvertTo-Json -Compress
}

param(
  [Parameter(Mandatory)][ValidateSet('sample', 'play')][string]$Action,
  [Parameter(Mandatory)][string]$AudioPath
)
$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
if ($Action -eq 'play') {
  $stream = [IO.File]::OpenRead($AudioPath)
  try {
    $player = [System.Media.SoundPlayer]::new($stream)
    try {
      $player.Load()
      $player.PlaySync()
    } finally { $player.Dispose() }
  } finally { $stream.Dispose() }
  exit 0
}
Add-Type -AssemblyName System.Speech
$french = [Globalization.CultureInfo]::GetCultureInfo('fr-FR')

$voice = [System.Speech.Synthesis.SpeechSynthesizer]::new()
try {
  $voice.SelectVoiceByHints([System.Speech.Synthesis.VoiceGender]::Female,
    [System.Speech.Synthesis.VoiceAge]::Adult, 0, $french)
  if ($voice.Voice.Culture.Name -ne 'fr-FR') { throw 'Voix Windows fr-FR absente' }
  $voice.SetOutputToWaveFile($AudioPath)
  $prompt = [System.Speech.Synthesis.PromptBuilder]::new($french)
  $prompt.AppendBreak([TimeSpan]::FromMilliseconds(5500))
  $prompt.AppendText([Console]::In.ReadToEnd())
  $prompt.AppendBreak([TimeSpan]::FromSeconds(9))
  $voice.Speak($prompt)
} finally { $voice.Dispose() }

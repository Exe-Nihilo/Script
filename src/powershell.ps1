# Script runs this when a PowerShell tab opens, after your own profile.
# It changes how things look, nothing else. The numbers are colours of the
# theme, so text follows a theme change.
Remove-Item Env:SCRIPT_START -ErrorAction Ignore
$global:ScriptEsc = [string][char]27
try { [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false) } catch {}

function global:Get-ScriptBranch([string]$at) {
    while ($at) {
        $git = [IO.Path]::Combine($at, '.git')
        if ([IO.File]::Exists($git)) {
            # A worktree: the file says where the rest is.
            $to = ([IO.File]::ReadAllText($git) -replace '^gitdir:\s*', '').Trim()
            $git = [IO.Path]::Combine($at, $to)
        }
        $head = [IO.Path]::Combine($git, 'HEAD')
        if ([IO.File]::Exists($head)) {
            $h = [IO.File]::ReadAllText($head).Trim()
            if ($h -like 'ref: refs/heads/*') { return $h.Substring(16) }
            return $h.Substring(0, [Math]::Min(7, $h.Length))
        }
        $at = [IO.Path]::GetDirectoryName($at)
    }
}

# A prompt of your own stays as it is.
if ("$function:prompt" -like '*PS $($executionContext.SessionState.Path.CurrentLocation)*') {
    function global:prompt {
        $ok = $?
        $code = $global:LASTEXITCODE
        $e = $global:ScriptEsc
        $path = "$($executionContext.SessionState.Path.CurrentLocation.ProviderPath)"
        $out = "$e]9;9;$path$e\"
        $short = $path
        if ($HOME -and ($path -eq $HOME -or $path.StartsWith("$HOME\"))) { $short = '~' + $path.Substring($HOME.Length) }
        $parts = @($short.TrimEnd('\').Split('\'))
        $last = $parts[-1]
        $title = if ($last) { $last } else { $path }
        try { $Host.UI.RawUI.WindowTitle = $title } catch {}
        $before = @($parts | Select-Object -SkipLast 1)
        if ($before.Count -gt 3) { $before = @($before[0], ([string][char]0x2026), $before[-1]) }
        if ($before.Count) { $out += "$e[34m" + ($before -join '\') + '\' }
        $out += "$e[1;94m$last$e[0m"
        $branch = Get-ScriptBranch $path
        if ($branch) { $out += " $e[35m$branch$e[0m" }
        $last = Get-History -Count 1
        if ($last -and $last.Id -ne $global:ScriptLast) {
            $took = $last.EndExecutionTime - $last.StartExecutionTime
            if ($null -ne $global:ScriptLast -or $took.TotalSeconds -ge 2) {
                if ($took.TotalMinutes -ge 1) { $out += " $e[33m{0}m {1}s$e[0m" -f [int][Math]::Floor($took.TotalMinutes), $took.Seconds }
                elseif ($took.TotalSeconds -ge 2) { $out += " $e[33m{0:0.0}s$e[0m" -f $took.TotalSeconds }
            }
            $global:ScriptLast = $last.Id
        }
        $color = if ($ok) { 95 } else { 91 }
        $global:LASTEXITCODE = $code
        "$out $e[1;${color}m$([char]0x276F)$e[0m "
    }
}

# What you type.
try {
    $e = $ScriptEsc
    Set-PSReadLineOption -Colors @{
        Command = "$e[96m"; Parameter = "$e[35m"; String = "$e[32m"; Number = "$e[93m"; Variable = "$e[94m"
        Operator = "$e[33m"; Keyword = "$e[95m"; Type = "$e[36m"; Member = "$e[34m"; Comment = "$e[90m"
        Default = "$e[97m"; Error = "$e[91m"; Emphasis = "$e[93m"; ContinuationPrompt = "$e[90m"
    } -ErrorAction Stop
} catch {}
try {
    $c = $Host.PrivateData
    foreach ($k in 'Error', 'Warning', 'Debug', 'Verbose') { $c."${k}BackgroundColor" = $Host.UI.RawUI.BackgroundColor }
    $c.ErrorForegroundColor = 'Red'; $c.WarningForegroundColor = 'Yellow'; $c.DebugForegroundColor = 'Blue'; $c.VerboseForegroundColor = 'Cyan'
    $c.ProgressBackgroundColor = $Host.UI.RawUI.BackgroundColor; $c.ProgressForegroundColor = 'Magenta'
} catch {}

# Listed files.
$global:ScriptKinds = @{}
foreach ($k in @(
        @('32', 'exe bat cmd ps1 sh msi com'),
        @('36', 'rs cs cpp h hpp c js ts jsx tsx py go java razor html css scss sql lua vue swift kt rb php uplugin uproject sln csproj'),
        @('33', 'json toml yaml yml xml ini config lock env props targets editorconfig gitignore'),
        @('95', 'png jpg jpeg gif svg webp bmp ico psd mp4 mkv mov avi mp3 wav flac ogg m4a uasset umap'),
        @('91', 'zip 7z rar gz tar xz iso cab'),
        @('97', 'md txt pdf doc docx rtf xls xlsx csv'),
        @('90', 'log tmp bak old pdb cache'))) { foreach ($x in $k[1].Split(' ')) { $ScriptKinds['.' + $x] = $k[0] } }

function global:Format-ScriptFile($f) {
    $e = $global:ScriptEsc
    $size = ''
    if ($f -is [IO.FileInfo]) {
        $n = [double]$f.Length; $u = 0
        while ($n -ge 1000 -and $u -lt 4) { $n /= 1024; $u++ }
        $size = if ($u) { '{0:0.0} {1}' -f $n, 'BKMGT'[$u] } else { "$n B" }
        $color = $global:ScriptKinds[$f.Extension.ToLowerInvariant()]
        if (-not $color) { $color = '39' }
        $name = $f.Name
    } else { $color = '1;94'; $name = $f.Name + '\' }
    if ($f.Attributes -band [IO.FileAttributes]::Hidden) { $color = '90' }
    $link = if ($f.LinkType) { " $e[90m-> $($f.Target)" } else { '' }
    "$e[90m{0:yyyy-MM-dd HH:mm}  $e[33m{1,8}  $e[0;${color}m{2}$link$e[0m" -f $f.LastWriteTime, $size, $name
}
try { Update-FormatData -PrependPath $env:SCRIPT_FILES -ErrorAction Stop } catch {}
Remove-Item Env:SCRIPT_FILES -ErrorAction Ignore

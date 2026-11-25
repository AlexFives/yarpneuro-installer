param([string]$PromptFile, [string]$Out, [string]$Model)

function Invoke-YarpNeuroImage([string]$PromptFile, [string]$Out, [string]$Model) {
    if ([string]::IsNullOrEmpty($Model)) { $Model = [Environment]::GetEnvironmentVariable('YARPNEURO_IMAGE_MODEL', 'Process') }
    if ([string]::IsNullOrEmpty($Model)) { $Model = [Environment]::GetEnvironmentVariable('BIFROST_IMAGE_MODEL', 'Process') }
    if ([string]::IsNullOrEmpty($Model)) { $Model = 'openai/gpt-6.1-terra' }
    if ($Model -notmatch '^[a-zA-Z0-9._/-]+$') { throw 'Недопустимое имя модели.' }
    if ([string]::IsNullOrEmpty($PromptFile) -or -not (Test-Path -LiteralPath $PromptFile -PathType Leaf)) { throw 'Не удалось прочитать файл запроса.' }
    try { $promptText = [IO.File]::ReadAllText($PromptFile, (New-Object Text.UTF8Encoding($false, $true))) }
    catch { throw 'Не удалось прочитать UTF-8 файл запроса.' }
    $size = [Text.Encoding]::UTF8.GetByteCount($promptText)
    if ($size -eq 0 -or $size -gt 32000) { throw 'Размер файла запроса должен быть от 1 до 32000 байт.' }
    if ([string]::IsNullOrEmpty($Out) -or [IO.Path]::GetExtension($Out) -ine '.png') { throw 'Укажите путь к новому PNG-файлу.' }
    $outPath = [IO.Path]::GetFullPath($Out)
    if ((Test-Path -LiteralPath $outPath) -or -not [IO.Directory]::Exists([IO.Path]::GetDirectoryName($outPath))) { throw 'Файл результата уже существует или каталог не найден.' }
    $taskHome = [Environment]::GetEnvironmentVariable('USERPROFILE', 'Process')
    if ([string]::IsNullOrEmpty($taskHome)) { $taskHome = [Environment]::GetFolderPath([Environment+SpecialFolder]::UserProfile) }
    $keyPath = Join-Path $taskHome '.yarpneuro-desktop/chatgpt-gateway-key'
    if (-not [IO.File]::Exists($keyPath)) { $keyPath = Join-Path $taskHome '.bifrost-desktop/chatgpt-gateway-key' }
    try { $key = [IO.File]::ReadAllText($keyPath).TrimEnd("`r", "`n") }
    catch { throw 'Ключ YarpNeuro не найден. Запустите настройку ChatGPT Desktop.' }
    if ([string]::IsNullOrEmpty($key) -or $key -match '[^\x21-\x7e]|["'']' -or $key -match '^Bearer') { throw 'Сохранённый ключ YarpNeuro имеет неверный формат.' }
    $body = @{ model = $Model; input = $promptText; tools = @(@{ type = 'image_generation' }); stream = $false } | ConvertTo-Json -Depth 10 -Compress
    try {
        $response = Invoke-RestMethod -Method Post -Uri 'https://neuro.tfcp.ru/v1/responses' -Headers @{ 'x-bf-vk' = $key } -ContentType 'application/json' -Body ([Text.Encoding]::UTF8.GetBytes($body)) -TimeoutSec 300 -MaximumRedirection 0 -ErrorAction Stop
    } catch { throw 'Запрос к YarpNeuro не выполнен. Проверьте сеть, права ключа и поддержку генерации изображений.' }
    $image = $null
    foreach ($item in @($response.output)) { if ($item.type -ceq 'image_generation_call' -and -not [string]::IsNullOrEmpty($item.result)) { $image = $item.result; break } }
    if ([string]::IsNullOrEmpty($image)) { throw 'Шлюз не вернул изображение в ожидаемом формате.' }
    try { $bytes = [Convert]::FromBase64String($image) }
    catch { throw 'Некорректные данные изображения.' }
    $signature = [byte[]](137, 80, 78, 71, 13, 10, 26, 10)
    if ($bytes.Length -lt 8) { throw 'Шлюз вернул данные, которые не являются PNG.' }
    for ($i = 0; $i -lt 8; $i++) { if ($bytes[$i] -ne $signature[$i]) { throw 'Шлюз вернул данные, которые не являются PNG.' } }
    $temp = Join-Path ([IO.Path]::GetDirectoryName($outPath)) ('.yarpneuro-image-' + [guid]::NewGuid().ToString('N') + '.tmp')
    try {
        $stream = [IO.File]::Open($temp, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
        try { $stream.Write($bytes, 0, $bytes.Length) } finally { $stream.Dispose() }
        [IO.File]::Move($temp, $outPath)
    } catch { throw 'Не удалось сохранить новый файл изображения.' }
    finally { if ([IO.File]::Exists($temp)) { [IO.File]::Delete($temp) } }
    Write-Output ('Изображение сохранено: ' + $outPath)
}

if ($MyInvocation.InvocationName -ne '.') {
    [Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
    try { Invoke-YarpNeuroImage -PromptFile $PromptFile -Out $Out -Model $Model }
    catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
}

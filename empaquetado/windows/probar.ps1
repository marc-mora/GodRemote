# Prueba el instalador de Windows de verdad: instala en silencio, abre lo
# instalado, lo vuelve a instalar encima como hace GodRemote al actualizarse
# (con /REABRIR=1) y comprueba que, con otra ventana abierta, no toca nada.
#
# Lo llama empaquetado/probar.sh, una vez por edicion. Instala GodRemote en la
# cuenta que lo ejecuta y al acabar lo quita: si ya hay uno instalado, no
# sigue.
#
# Windows PowerShell 5.1 lee los guiones sin marca BOM como ANSI: por eso el
# texto de este va SOLO EN ASCII (sin tildes ni enes).
param(
    [Parameter(Mandatory = $true)][string]$Instalador,
    [Parameter(Mandatory = $true)][string]$Ejecutable,
    [Parameter(Mandatory = $true)][string]$Id,
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Capturas
)
$ErrorActionPreference = 'Stop'

# Donde apunta el instalador que esta instalado (por usuario, sin permisos de
# administrador). La aplicacion mira ahi si su copia salio de un instalador.
$clave = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GodRemote.${Id}_is1"
$trabajo = Join-Path ([IO.Path]::GetTempPath()) ('godremote-' + [Guid]::NewGuid().ToString('N'))
$registro = Join-Path $trabajo 'instalador.log'
# La captura que dejaria GodRemote si se abriera cuando no debe.
$intruso = Join-Path $trabajo 'no-debe-abrirse.png'

function Paso([string]$texto) {
    Write-Host "== ${Ejecutable}: $texto"
}

# Arranca un programa (sin consola ni cuadros de por medio) y devuelve su
# proceso.
function Arrancar([string]$programa, [string]$argumentos) {
    $datos = New-Object System.Diagnostics.ProcessStartInfo
    $datos.FileName = $programa
    $datos.Arguments = $argumentos
    $datos.UseShellExecute = $false
    return [System.Diagnostics.Process]::Start($datos)
}

# Para un proceso y los que haya arrancado (el instalador es dos: el que se
# baja y el que saca en la carpeta temporal).
function Parar($proceso) {
    cmd.exe /c "taskkill /PID $($proceso.Id) /T /F >nul 2>&1"
    # (Vuelve antes de que acaben, y el siguiente usa los mismos ficheros.)
    [void]$proceso.WaitForExit(10000)
}

# Espera a que un proceso termine y devuelve su codigo de salida. Si pasa el
# plazo lo para, y es un fallo.
function Esperar($proceso, [int]$segundos, [string]$quien) {
    if (-not $proceso.WaitForExit($segundos * 1000)) {
        Parar $proceso
        throw "$quien no ha terminado en $segundos segundos: puede que espere a que alguien conteste a un cuadro de dialogo"
    }
    return $proceso.ExitCode
}

# El instalador, con los argumentos que le pasa GodRemote para actualizarse y
# los que se digan de mas.
function Instalar([string]$mas) {
    return (Arrancar $Instalador ('/SILENT /NORESTART /NOCLOSEAPPLICATIONS /LANG=es /LOG="{0}" {1}' -f $registro, $mas))
}

# Un fichero recien usado puede seguir cogido un momento: se insiste.
function Insistir([scriptblock]$accion) {
    for ($intento = 1; ; $intento++) {
        try {
            return (& $accion)
        } catch {
            if ($intento -ge 20) { throw }
            Start-Sleep -Milliseconds 500
        }
    }
}

function Huella([string]$ruta) {
    return (Insistir {
        $sha = [System.Security.Cryptography.SHA256]::Create()
        [BitConverter]::ToString($sha.ComputeHash([IO.File]::ReadAllBytes($ruta)))
    })
}

# Le pone un byte de mas al final: el programa sigue valiendo y se nota si
# alguien lo cambia.
function Marcar([string]$ruta) {
    Insistir {
        $abierto = [IO.File]::Open($ruta, [IO.FileMode]::Append)
        $abierto.WriteByte(0)
        $abierto.Close()
    }
}

# Los procesos del GodRemote instalado que siguen en marcha.
function EnMarcha([string]$programa) {
    $nombre = [IO.Path]::GetFileNameWithoutExtension($programa)
    return @(Get-Process -Name $nombre -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $programa })
}

# Hasta cuando se espera a que pase algo.
function Dentro([int]$segundos) {
    return (Get-Date).AddSeconds($segundos)
}

function Desinstalar {
    if (-not (Test-Path -LiteralPath $clave)) { return }
    $desinstalador = (Get-ItemProperty -LiteralPath $clave).UninstallString.Trim('"')
    $codigo = Esperar (Arrancar $desinstalador '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART') 120 'El desinstalador'
    # El que se ha arrancado termina un poco antes que la copia que lo borra.
    $limite = Dentro 30
    while ((Test-Path -LiteralPath $clave) -and ((Get-Date) -lt $limite)) { Start-Sleep -Milliseconds 500 }
    if ($codigo -ne 0 -or (Test-Path -LiteralPath $clave)) { throw "el desinstalador no ha terminado bien (codigo $codigo)" }
}

if (Test-Path -LiteralPath $clave) {
    Write-Host "::error title=Prueba del instalador::$Ejecutable ya esta instalado en esta cuenta. Esto es para una maquina de pruebas."
    exit 1
}

$resultado = 0
$mutex = $null
# Lo que abra el instalador lo hereda: pinta su ventana, guarda la captura
# donde se le dice y se cierra solo (src/ui/probe.rs).
$env:GODREMOTE_HOME = Join-Path $trabajo 'perfil'
New-Item -ItemType Directory -Force -Path $env:GODREMOTE_HOME, $Capturas | Out-Null
try {
    Paso 'instalar en silencio'
    $env:GODREMOTE_CAPTURA = $intruso
    $codigo = Esperar (Instalar '') 180 'El instalador'
    if ($codigo -ne 0) { throw "el instalador ha terminado con el codigo $codigo" }
    if (-not (Test-Path -LiteralPath $clave)) { throw "el instalador no ha dejado su clave en el registro ($clave): GodRemote no sabria que salio de el" }
    $datos = Get-ItemProperty -LiteralPath $clave
    $programa = Join-Path $datos.InstallLocation $Ejecutable
    if (-not (Test-Path -LiteralPath $programa)) { throw "no esta $programa" }
    $instalada = "$($datos.DisplayVersion)".Trim()
    if ($instalada -ne $Version) { throw "ha quedado instalada la version $instalada, y tendria que ser la $Version" }
    Write-Host "Instalado: $programa ($Version)"
    Start-Sleep -Seconds 5
    if ((Test-Path -LiteralPath $intruso) -or (EnMarcha $programa)) { throw 'sin /REABRIR=1, el instalador en silencio no tenia que abrir nada' }

    Paso 'abrir lo instalado'
    $captura = Join-Path $Capturas "instalado-$Id-windows.png"
    $env:GODREMOTE_CAPTURA = $captura
    $codigo = Esperar (Arrancar $programa '') 90 'GodRemote'
    if ($codigo -ne 0) { throw "GodRemote, recien instalado, no se ha abierto bien (codigo $codigo; los de la prueba de arranque estan en src/ui/probe.rs)" }
    if (-not (Test-Path -LiteralPath $captura)) { throw 'GodRemote, recien instalado, no ha dejado la captura de su ventana' }

    $original = Huella $programa
    Marcar $programa
    $marcado = Huella $programa
    $env:GODREMOTE_CAPTURA = $intruso

    # GodRemote tiene este mutex mientras hay una ventana suya abierta.
    Paso 'con otra ventana abierta, pedir que se cierre y esperar'
    $mutex = New-Object System.Threading.Mutex($false, "GodRemote.$Id")
    $proceso = Instalar '/REABRIR=1'
    if ($proceso.WaitForExit(20000)) { throw "con otra ventana abierta, el instalador ha terminado (codigo $($proceso.ExitCode)) en vez de pedir que se cierre" }
    Parar $proceso
    if ((Huella $programa) -ne $marcado) { throw 'el instalador ha cambiado el programa con otra ventana abierta' }

    Paso 'con otra ventana abierta y nadie que conteste, no instalar'
    $codigo = Esperar (Instalar '/REABRIR=1 /SUPPRESSMSGBOXES') 120 'El instalador'
    Write-Host "Ha terminado con el codigo $codigo."
    if ((Huella $programa) -ne $marcado) { throw 'el instalador ha cambiado el programa con otra ventana abierta' }
    if (Test-Path -LiteralPath $intruso) { throw 'el instalador ha abierto GodRemote sin haber instalado nada' }
    $mutex.Close()
    $mutex = $null

    Paso 'instalar encima con /REABRIR=1'
    $captura = Join-Path $Capturas "actualizado-$Id-windows.png"
    $env:GODREMOTE_CAPTURA = $captura
    $codigo = Esperar (Instalar '/REABRIR=1') 180 'El instalador'
    if ($codigo -ne 0) { throw "el instalador, encima de lo instalado, ha terminado con el codigo $codigo" }
    if ((Huella $programa) -ne $original) { throw 'el instalador no ha cambiado el programa que habia' }
    $limite = Dentro 90
    while (-not (Test-Path -LiteralPath $captura) -or (EnMarcha $programa)) {
        if ((Get-Date) -gt $limite) { throw 'GodRemote no se ha vuelto a abrir solo despues de actualizarse, o no se ha cerrado' }
        Start-Sleep -Milliseconds 500
    }
    Write-Host 'Se ha vuelto a abrir solo.'
} catch {
    Write-Host "::error title=Prueba del instalador ($Ejecutable)::$($_.Exception.Message)"
    if (Test-Path -LiteralPath $registro) {
        Write-Host '::group::Lo ultimo que ha apuntado el instalador'
        Get-Content -LiteralPath $registro -Tail 60 | ForEach-Object { Write-Host $_ }
        Write-Host '::endgroup::'
    }
    $resultado = 1
}

# Se deja como estaba. (Que falle esto no quita que el instalador valga.)
if ($mutex) { $mutex.Close() }
$env:GODREMOTE_CAPTURA = $null
try {
    Paso 'quitarlo'
    Desinstalar
    Remove-Item -LiteralPath $trabajo -Recurse -Force
} catch {
    Write-Host "::warning title=Prueba del instalador ($Ejecutable)::Al quitarlo: $($_.Exception.Message)"
}
exit $resultado

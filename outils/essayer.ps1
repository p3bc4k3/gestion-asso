# Lance le logiciel sur cet ordinateur avec des données fictives. Peut être relancé sans risque.
# Avec -Zero : efface d'abord les données de l'essai, après confirmation.
param([switch]$Zero)
Set-Location (Split-Path $PSScriptRoot)

function Arreter($message) { Write-Host "`n$message" -ForegroundColor Red; exit 1 }
function Docker-Pret { cmd /c "docker info >nul 2>&1"; return ($LASTEXITCODE -eq 0) }

if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
    Arreter "Docker Desktop n'est pas installé. Installez-le depuis https://www.docker.com/products/docker-desktop/ puis relancez Essayer."
}
if (-not (Docker-Pret)) {
    $appli = "$env:ProgramFiles\Docker\Docker\Docker Desktop.exe"
    if (Test-Path $appli) { Write-Host "Démarrage de Docker Desktop..."; Start-Process $appli }
    for ($i = 0; $i -lt 60 -and -not (Docker-Pret); $i++) { Start-Sleep 3 }
    if (-not (Docker-Pret)) { Arreter "Docker ne répond pas. Ouvrez Docker Desktop, attendez qu'il soit prêt, puis relancez Essayer." }
}

if (-not (Test-Path .env)) {
    $mdp = [guid]::NewGuid().ToString('N') + [guid]::NewGuid().ToString('N')
    [IO.File]::WriteAllText((Join-Path (Get-Location) '.env'), "MOT_DE_PASSE_BASE=$mdp`nPORT=8080`nESSAI_LOCAL=1`n")
}
if (-not (Select-String -Path .env -Pattern '^ESSAI_LOCAL=1' -Quiet)) {
    Arreter "Cette installation n'est pas un essai (ESSAI_LOCAL n'est pas à 1 dans .env). Rien n'a été lancé."
}
$port = 8080
$ligne = Select-String -Path .env -Pattern '^PORT=(\d+)'
if ($ligne) { $port = $ligne.Matches[0].Groups[1].Value }

if ($Zero) {
    $reponse = Read-Host "Toutes les données de cet essai seront effacées et remplacées par des données fictives neuves. Tapez OUI"
    if ($reponse -ne 'OUI') { Arreter "Annulé. Rien n'a été effacé." }
    docker compose down -v
    if ($LASTEXITCODE -ne 0) { Arreter "L'effacement a échoué. Copiez les dernières lignes ci-dessus." }
}

# Un partage resté actif, si sa fenêtre a été fermée par la croix.
cmd /c "docker rm -f gestion-asso-partage >nul 2>&1"
Write-Host "Préparation du logiciel. La première fois, comptez plusieurs minutes."
docker compose build
if ($LASTEXITCODE -ne 0) { Arreter "La construction a échoué. Copiez les dernières lignes ci-dessus." }
docker compose up -d --wait base
if ($LASTEXITCODE -ne 0) { Arreter "La base de données n'a pas démarré. Copiez les dernières lignes ci-dessus." }
# Refusé sans effet si la base contient déjà quelque chose.
$config = "prive\association.json"
if (Test-Path $config) {
    cmd /c "docker compose run --rm -T app gestion-asso demo --config < $config >nul 2>&1"
    # Réglages de l'association : appliqués une fois, puis seulement si le fichier change.
    cmd /c "docker compose run --rm -T app gestion-asso configurer < $config"
    if ($LASTEXITCODE -ne 0) { Arreter "Le fichier $config n'a pas pu être appliqué. Copiez les dernières lignes ci-dessus." }
} else {
    cmd /c "docker compose run --rm app gestion-asso demo >nul 2>&1"
}
docker compose up -d
if ($LASTEXITCODE -ne 0) { Arreter "Le démarrage a échoué. Si le port $port est déjà pris, changez PORT dans le fichier .env puis relancez." }

$adresse = "http://localhost:$port"
Write-Host "Attente du démarrage..."
$pret = $false
for ($i = 0; $i -lt 40 -and -not $pret; $i++) {
    # Adresse directe et sans proxy : sous Windows, « localhost » peut répondre trop lentement pour ce contrôle.
    & curl.exe --silent --fail --noproxy "*" --max-time 10 --output NUL "http://127.0.0.1:$port/sante-service"
    if ($LASTEXITCODE -eq 0) { $pret = $true } else { Start-Sleep 1 }
}
if (-not $pret) {
    docker compose ps
    docker compose logs --tail 30 app
    Arreter "Le contrôle automatique n'a pas abouti. Essayez d'ouvrir $adresse dans votre navigateur. Si la page ne s'affiche pas, copiez les lignes ci-dessus."
}

Write-Host "`nC'est prêt : $adresse" -ForegroundColor Green
Write-Host "E-mail       : demo@exemple.fr"
Write-Host "Mot de passe : demonstration-locale"
Write-Host "`nPour arrêter : docker compose stop      Pour tout effacer : docker compose down -v"
Start-Process $adresse

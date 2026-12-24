# Donne un lien temporaire vers l'essai de cet ordinateur, réservé aux adresses e-mail choisies.
Set-Location (Split-Path $PSScriptRoot)
$nom = "gestion-asso-partage"

function Arreter($message) { Write-Host "`n$message" -ForegroundColor Red; exit 1 }

if (-not (Test-Path .env) -or -not (Select-String -Path .env -Pattern '^ESSAI_LOCAL=1' -Quiet)) {
    Arreter "Cette installation n'est pas un essai. Rien n'a été partagé."
}
$port = 8080
$ligne = Select-String -Path .env -Pattern '^PORT=(\d+)'
if ($ligne) { $port = $ligne.Matches[0].Groups[1].Value }
& curl.exe --silent --fail --noproxy "*" --max-time 10 --output NUL "http://127.0.0.1:$port/sante-service"
if ($LASTEXITCODE -ne 0) { Arreter "Le logiciel n'est pas démarré. Lancez d'abord Essayer, puis Partager." }

Write-Host "Vos testeurs verront les données de votre essai. Ne partagez que des données fictives." -ForegroundColor Yellow
$saisie = Read-Host "`nAdresses e-mail des testeurs, séparées par des virgules"
$mails = @($saisie -split '[,;\s]+' | Where-Object { $_ })
if ($mails.Count -eq 0) { Arreter "Aucune adresse. Rien n'a été partagé." }
foreach ($m in $mails) {
    if ($m -notmatch '^[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$') { Arreter "Adresse non valable : $m. Rien n'a été partagé." }
}

cmd /c "docker compose exec -T app gestion-asso compte-bureau"
if ($LASTEXITCODE -ne 0) { Arreter "Le compte de test n'a pas pu être créé. Lancez Essayer pour mettre à jour, puis réessayez." }
Write-Host "Préparation du lien..."
cmd /c "docker rm -f $nom >nul 2>&1"
cmd /c "docker compose pull partage"
if ($LASTEXITCODE -ne 0) { Arreter "Le téléchargement a échoué. Vérifiez votre connexion Internet." }

try {
    # Sans --allowed-mail, le lien serait ouvert à tous : on ne lance jamais le tunnel sans.
    $acces = ($mails | ForEach-Object { "--allowed-mail $_" }) -join ' '
    cmd /c "docker compose run -d --no-deps --name $nom partage tunnel --no-autoupdate --url http://app:8080 $acces >nul"
    $lien = $null
    for ($i = 0; $i -lt 45 -and -not $lien; $i++) {
        Start-Sleep 2
        $trace = (cmd /c "docker logs $nom 2>&1") -join "`n"
        $lien = [regex]::Matches($trace, 'https://[a-z0-9-]+\.trycloudflare\.com') | ForEach-Object { $_.Value } | Where-Object { $_ -notmatch '//(login|api)\.' } | Select-Object -First 1
    }
    if (-not $lien) { Write-Host $trace; Arreter "Le lien n'a pas pu être créé. Copiez les lignes ci-dessus." }

    $message = @"
Bonjour,

Peux-tu essayer le futur logiciel du club ? Les adhérents sont fictifs, tu peux tout toucher.

1. Ouvre $lien
2. Indique ton adresse e-mail, puis le code reçu par e-mail.
3. Connecte-toi : bureau@exemple.fr / demonstration-locale

Trois choses à essayer :
- trouver le téléphone de la maman de Léa Dupont ;
- enregistrer un paiement en 3 chèques pour la famille Petit ;
- créer la facture de Lina Roux.

Tu peux aussi jouer une famille qui s'inscrit, avec un nom inventé : $lien/inscription

Dis-moi où tu as hésité, même un peu. Le lien ne marche qu'aujourd'hui.
"@
    Write-Host "`nMessage à envoyer à vos testeurs :`n" -ForegroundColor Green
    Write-Host $message
    try { Set-Clipboard -Value $message; Write-Host "`nLe message est copié : collez-le dans votre e-mail ou votre messagerie." -ForegroundColor Green } catch { }
    Write-Host "`nLaissez cette fenêtre ouverte et l'ordinateur allumé, sans mise en veille."
    Read-Host "Appuyez sur Entrée pour arrêter le partage" | Out-Null
} finally {
    cmd /c "docker rm -f $nom >nul 2>&1"
    Write-Host "Partage arrêté : le lien ne fonctionne plus." -ForegroundColor Green
}

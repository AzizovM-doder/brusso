# Пакетҳои Linux

`sudo dnf install brusso` ва `sudo apt install brusso` аз репои худи мо дар
GitHub Pages. Танҳо x86_64: Fedora, Debian 12+, Ubuntu 24.04+.

## Насб

Агар пештар бо `./install.sh` насб карда бошед, аввал `./install.sh uninstall`
(вагарна нусхаи кӯҳна дар `~/.local/bin` пештар кор мекунад).

Fedora:

```bash
sudo curl -fsSLo /etc/yum.repos.d/brusso.repo https://azizovm-doder.github.io/brusso/rpm/brusso.repo
sudo dnf install brusso
```

Debian / Ubuntu:

```bash
sudo curl -fsSLo /etc/apt/sources.list.d/brusso.sources https://azizovm-doder.github.io/brusso/deb/brusso.sources
sudo apt update && sudo apt install brusso
```

## Як бор барои соҳиби репо

1. Калиди имзо (бе парол, танҳо барои пакетҳо) ва гузоштани он ба GitHub:

   ```bash
   sudo dnf install gh
   gh auth login
   gpg --batch --pinentry-mode loopback --passphrase '' \
     --quick-gen-key 'Brusso packages' rsa4096 sign never
   gpg --armor --export-secret-keys 'Brusso packages' |
     gh secret set GPG_PRIVATE_KEY -R AzizovM-doder/brusso
   ```

   Калиди махфиро ба чат, файл ё каси дигар нафиристед.

2. Репо → **Settings → Pages → Source: GitHub Actions**.
3. **Actions → Packages → Run workflow**.

Баъд ҳар push ба `main`, ки кодро тағйир медиҳад, версияи нав нашр мекунад.

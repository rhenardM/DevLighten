# DevLighten

Trouve ce que tes projets de développement gaspillent sur ton disque, et ne supprime que ce qui peut être recréé.
Pour macOS, Windows et Linux.

**[Guide illustré](https://rhenardm.github.io/DevLighten/)** : installer, ouvrir malgré les avertissements, faire le ménage.
[English version](README.md)

## Installer

**Mac, en une commande** (sans avertissement ; relance-la pour mettre à jour) :

```bash
curl -fsSL https://rhenardm.github.io/DevLighten/install.sh | sh
```

**Ou avec un fichier, pour tous les systèmes.** Télécharge le fichier de ton système sur la **[page Releases](https://github.com/rhenardM/DevLighten/releases)** : « Latest » est la version de
production, « Test version » vient du dernier commit.

| Système | Fichier | Remarque |
|---|---|---|
| macOS 14+ | `.dmg` | glisse DevLighten dans Applications |
| Windows 10+ (64 bits) | `-setup.exe` | sans droits administrateur |
| Ubuntu 24.04+, Debian 13+ | `.deb` | `sudo apt install ./devlighten_*.deb` |
| Autre Linux | `.tar.gz` | contient `devlighten` et `devlighten-gui` |

Les installateurs ne sont pas signés. Windows SmartScreen affiche un avertissement :
Informations complémentaires → Exécuter quand même.
Avec le `.dmg`, macOS bloque le premier lancement : autorise-le dans Réglages Système → Confidentialité et sécurité → Ouvrir quand même.

**Ligne de commande :** il faut [Rust](https://rustup.rs). Depuis ce dossier :

```bash
cargo install --path . --locked
```

## Générer les installateurs

Chacun se fabrique sur son propre système, dans `dist` :

```bash
scripts/make-app.sh        # macOS, avec Xcode
scripts/make-linux.sh      # Debian ou Ubuntu
scripts/make-windows.ps1   # Windows, avec Inno Setup
```

Sur macOS, `UNIVERSAL=1` ajoute les Mac Intel, `SIGN_IDENTITY="Developer ID Application: …"` signe avec ton certificat.

## Utiliser

```bash
devlighten scan                                     # ce qui prend de la place (lecture seule)
devlighten scan ~/Workspace --inactive 60           # projets inactifs depuis 60 jours
devlighten clean                                    # simulation, ne supprime rien
devlighten clean --apply                            # supprime le « sans risque », après une question
devlighten clean --confirm --inactive 60 --apply    # aussi les dépendances, une question pour chacune
devlighten clean --docker --apply                   # aussi le cache de build Docker
devlighten history
devlighten alert on                                 # notification hebdomadaire, macOS seulement, ne supprime rien
```

Pour l'avoir en français, dans `~/.config/devlighten/config.toml` :

```toml
lang = "fr"
exclude = ["~/Workspace/important"]   # jamais analysé
```

## Sécurité

Rien n'est supprimé sans `--apply`. **La suppression est définitive : pas de Corbeille.**

| Niveau | Sens | `clean` |
|---|---|---|
| sans risque | se recrée tout seul, ignoré par git | oui |
| à confirmer | à réinstaller, ou non ignoré par git | seulement avec `--confirm` |
| bloqué | utilisé, suivi par git, sans fichier de verrouillage… | jamais |

Chaque élément est revérifié juste avant sa suppression. Les livrables (APK, AAB, IPA, JAR…) sont conservés.
Les images, conteneurs et volumes Docker ne sont jamais touchés.

## Limites

- Les modifications faites à la main dans `node_modules` ou `vendor` ne sont pas détectées et seraient perdues.
- Un paquet privé qui n'est plus disponible ne pourra pas être réinstallé.
- Les exécutables Rust de `target` sont considérés comme recréables : copie ceux que tu veux garder.
- Sous Windows, les fichiers ouverts ne sont détectés qu'à la suppression : l'élément est alors ignoré.
- Un `git checkout` peut faire paraître un projet récent.

## Publier une version

- **Test :** chaque push sur `main` remplace la préversion « Test version ».
- **Production :** mets la même version dans `Cargo.toml` et `gui/Cargo.toml`, lance `cargo check --workspace`, commite et
  pousse sur `main`, puis `git tag v0.4.0 && git push origin v0.4.0`.

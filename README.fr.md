# balai

Trouve ce que tes projets de développement gaspillent sur ton Mac, et ne supprime que ce qui peut être recréé.
[English version](README.md)

## Installer

**Application :** ouvre le `.dmg` et glisse balai dans Applications.
Elle n'est pas notariée par Apple : si macOS bloque le premier lancement, autorise-la dans
Réglages Système → Confidentialité et sécurité → Ouvrir quand même.

**Ligne de commande :** il faut macOS et [Rust](https://rustup.rs). Depuis ce dossier :

```bash
cargo install --path . --locked
```

## Générer l'installateur

Il faut Xcode. Crée `dist/balai.app` et `dist/balai-<version>-<arch>.dmg` :

```bash
scripts/make-app.sh
```

`UNIVERSAL=1` ajoute les Mac Intel, `SIGN_IDENTITY="Developer ID Application: …"` signe avec ton certificat.

## Utiliser

```bash
balai scan                                     # ce qui prend de la place (lecture seule)
balai scan ~/Workspace --inactive 60           # projets inactifs depuis 60 jours
balai clean                                    # simulation, ne supprime rien
balai clean --apply                            # supprime le « sans risque », après une question
balai clean --confirm --inactive 60 --apply    # aussi les dépendances, une question pour chacune
balai clean --docker --apply                   # aussi le cache de build Docker
balai history
balai alert on                                 # notification hebdomadaire, ne supprime rien
```

Pour l'avoir en français, dans `~/.config/balai/config.toml` :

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
- Un `git checkout` peut faire paraître un projet récent.

# Éditeur photo

Éditeur de photos non destructif de type Lightroom, écrit en Rust. Cible actuelle : Windows 11 (x64).

## Commandes

```powershell
cargo run                        # lancer en développement
cargo run -- D:\mes\photos       # idem, en important un dossier
cargo test --workspace           # tests
cargo clippy --workspace --all-targets
cargo build --release            # target\release\editeur-photo.exe
```

Prérequis : Rust stable (`x86_64-pc-windows-msvc`) et les Build Tools C++ de Visual Studio.

## Architecture

| Crate | Rôle | Dépend de |
|---|---|---|
| `photo-core` | Décodage, développement RAW et rendu des réglages | – |
| `photo-catalog` | Photos référencées et réglages (SQLite), parcours des dossiers | `photo-core` |
| `photo-app` | Interface egui, tâches en arrière-plan | les deux |

Les fichiers d'origine ne sont jamais modifiés : l'image affichée est recalculée à partir de la source et de `DevelopSettings`.

Pour ajouter un réglage : un champ dans `DevelopSettings`, son calcul dans `render` (`photo-core/src/develop.rs`), un curseur dans `develop_panel` (`photo-app/src/app.rs`).

## Vues

- **Explorateur** (E) : arborescence des dossiers, photo sélectionnée et vignettes du dossier. Parcourir un dossier n'ajoute rien au catalogue ; le bouton « Importer » le fait.
- **Bibliothèque** (G) : vignettes de tout le catalogue.
- **Développement** (D) : réglages de la photo sélectionnée.

## Catalogue

Les photos importées et leurs réglages sont enregistrés automatiquement dans `%LOCALAPPDATA%\editeur-photo\catalogue.db`. Les vignettes, créées en arrière-plan à l'import, y sont aussi conservées. Pour utiliser un autre fichier, définir la variable d'environnement `EDITEUR_PHOTO_CATALOGUE`.

## Limites actuelles

- Les vignettes montrent la photo d'origine, sans les réglages appliqués.
- RAW : seuls les capteurs Bayer sont développés (pas de X-Trans, sRAW ni monochrome). Le rendu est ajusté et vérifié sur des CR2 de Canon EOS 5D Mark IV ; les autres formats (CR3, NEF, ARW…) n'ont pas été testés.
- L'aperçu RAW est calculé en demi-définition (un pixel par bloc de 2×2 photosites), sans réduction du bruit ni correction d'objectif.
- Une photo déplacée ou renommée hors du logiciel n'est plus retrouvée, et rien ne permet encore de retirer une photo du catalogue.
- JPEG, PNG et TIFF lus en 8 bits sRGB, profils ICC ignorés.

## Étapes proposées

1. Dématriçage pleine définition, pour le zoom à 100 % et l'export
2. Écran d'import : arborescence, cases à cocher, progression
3. Film fixe
4. Histogramme, balance des blancs, hautes lumières et ombres
5. Export JPEG/TIFF en pleine résolution
6. Rendu sur GPU (wgpu)

## Licence

Apache 2.0, voir [LICENSE](LICENSE). Le décodage RAW utilise [rawler](https://github.com/dnglab/dnglab), sous LGPL 2.1 : cette licence s'applique aussi à la distribution de l'exécutable.

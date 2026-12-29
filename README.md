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
| `photo-core` | Décodage et rendu des réglages | – |
| `photo-catalog` | Photos référencées, réglages, parcours des dossiers | `photo-core` |
| `photo-app` | Interface egui, tâches en arrière-plan | les deux |

Les fichiers d'origine ne sont jamais modifiés : l'image affichée est recalculée à partir de la source et de `DevelopSettings`.

Pour ajouter un réglage : un champ dans `DevelopSettings`, son calcul dans `render` (`photo-core/src/develop.rs`), un curseur dans `develop_panel` (`photo-app/src/app.rs`).

## Limites actuelles

- Les CR2 sont affichés à partir du JPEG développé par l'appareil, pas des données du capteur : les hautes lumières brûlées ne sont pas récupérables.
- Les autres RAW (CR3, NEF, ARW…) sont catalogués mais pas affichés.
- Le catalogue et les réglages sont perdus à la fermeture.
- Traitement en 8 bits sRGB, profils ICC ignorés.

## Étapes proposées

1. Décodage RAW complet des CR2
2. Catalogue persistant (SQLite)
3. Écran d'import : arborescence, vignettes, cases à cocher, progression
4. Grille de vignettes et film fixe
5. Histogramme, balance des blancs, hautes lumières et ombres
6. Export JPEG/TIFF en pleine résolution
7. Rendu sur GPU (wgpu)

## Licence

Apache 2.0, voir [LICENSE](LICENSE).

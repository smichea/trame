# Validation de Trame 2.0

Sur les deux bibliothèques d’Osage étudiées, la somme des médianes de
validation après édition diminue de **88,13 %** avec les niveaux
d’optimisation d’Osage et de **87,97 %** avec le protocole de
[Trame 1.0](validation-1.0.md). L’audio explique l’essentiel du gain.
Le seuil de 80 % porte sur le corpus, et la géométrie seule reste en
dessous de ce seuil.

Mesures du 29 décembre 2026 sous Linux x86-64, Intel Core i5-1335U,
Intel Iris Xe et Rust 1.99.0. D’autres compilations étaient en cours.
Les mesures de temps de réponse utilisent un processus Trame optimisé,
le pilote Python et ses processus enfants sur les processeurs logiques
0 à 3. Ces deux campagnes indépendantes ne permettent pas d’isoler
l’effet du choix du profil entre elles.

## Validation après modification

Les durées sont des médianes de **neuf éditions par stratégie et par
bibliothèque**, compilation comprise. Les colonnes de temps sont en
millisecondes. Chaque test sélectionné est effectivement rejoué.

| Profil Cargo de référence | Bibliothèque | Tests sélectionnés | Cargo complet | Trame local | Gain |
| --- | --- | ---: | ---: | ---: | ---: |
| Osage, niveau 0 | Géométrie | 2 sur 13 | 477,98 | 383,42 | 19,78 % |
| Osage, niveau 3 | Analyse audio | 1 sur 78 | 9 470,27 | 797,83 | 91,58 % |
| **Somme des médianes** | **Osage** | | **9 948,25** | **1 181,25** | **88,13 %** |
| Pilote 1.0, niveau 2 | Géométrie | 2 sur 13 | 1 168,07 | 374,36 | 67,95 % |
| Pilote 1.0, niveau 2 | Analyse audio | 1 sur 78 | 9 302,80 | 885,55 | 90,48 % |
| **Somme des médianes** | **Pilote 1.0** | | **10 470,87** | **1 259,91** | **87,97 %** |

Le calcul de [Cadence](../apps/cadence/metrics.trame) est
`100 × (1 − somme_après / somme_avant)`. Cela représente une édition
typique de chaque cas. Pour vérifier la sensibilité à cet indicateur,
la somme des 18 durées brutes passe de 89,42 à 11,18 s avec les niveaux
d’Osage (87,49 %) et de 93,58 à 11,01 s avec le pilote 1.0 (88,24 %).

### Rejouer le rapport sans Osage

Les journaux contiennent les temps en nanosecondes et les comptes de
tests. Les chemins locaux et les noms des tests individuels ont été
retirés. Le [convertisseur](../scripts/to_csv.py) vérifie les contrôles
différentiels et apparie les mêmes variantes dans chaque cycle.

| Campagne | Échantillons et témoins | Entrée de Cadence |
| --- | --- | --- |
| Niveaux d’Osage | [JSONL](mesures-osage-2.0.jsonl) | [CSV](editions-osage-2.0.csv) |
| Pilote 1.0 | [JSONL](mesures-2.0.jsonl) | [CSV](editions-2.0.csv) |

```sh
cargo build --locked --release
t=target/release/trame
mkdir -p .trame
$t app build apps/cadence/main.trame .trame/cadence --static
for suffix in osage-2.0 2.0; do
  python3 scripts/to_csv.py "docs/mesures-$suffix.jsonl" > .trame/editions.csv
  diff -u "docs/editions-$suffix.csv" .trame/editions.csv
  env -i .trame/cadence .trame/editions.csv - 80
done
```

Le seuil utilise la valeur avant arrondi. Une sortie en échec conserve
le rapport pour examiner le résultat.

### Refaire les mesures sur le code

Utiliser Python 3.11 ou ultérieur, Cargo, les outils de couverture LLVM
compatibles avec Rust et une copie voisine d’Osage qui contient les deux
bibliothèques. Le [pilote](../scripts/validate.py) s’arrête si les
fragments à éditer ont changé. Chaque bibliothèque est copiée dans un
workspace temporaire indépendant. L’option `--osage-profiles` reprend
ses niveaux d’optimisation dans le manifeste d’Osage. La copie ne
reproduit ni les autres paquets du workspace ni ses options de liaison.

```sh
set -eu
mkdir -p .trame
t="$PWD/target/release/trame"
nice -n 10 ionice -c3 taskset -c 0-3 python3 scripts/validate.py ../osage \
  --trame "$t" --local --samples 5 --rounds 3 --osage-profiles > .trame/osage.jsonl
nice -n 10 ionice -c3 taskset -c 0-3 python3 scripts/validate.py ../osage \
  --trame "$t" --local --samples 5 --rounds 3 > .trame/pilote.jsonl
for run in osage pilote; do
  python3 scripts/to_csv.py ".trame/$run.jsonl" > ".trame/$run.csv"
  "$t" app run apps/cadence/main.trame ".trame/$run.csv" - 80
done
```

1. `record` construit l’index et la couverture par test. Une première
   édition valide est contrôlée par `certify` avec la suite de référence
   entière. Cette étape initiale, hors chronométrage des éditions, coûte
   3,05 s pour la géométrie et 15,18 s pour l’audio avec les niveaux d’Osage.
2. Cinq répétitions sans modification servent à mesurer la réutilisation
   d’un binaire de test. Elles ne participent pas aux gains annoncés.
3. Trois cycles alternent six éditions de corps équivalentes. Chaque
   stratégie reçoit chacune des trois variantes une fois par cycle.
   Le chronomètre part après l’écriture du fichier et s’arrête à la
   réponse du service ou à la fin de Cargo. Le pilote refuse une réponse
   Trame qui réutiliserait l’ancien binaire après édition.
4. Le témoin exécute `cargo test --frozen --lib -p PAQUET -- --test-threads=1`.
   Trame utilise le service résident, le graphe et un profil incrémental
   isolé sans optimisation ni informations de débogage pour le paquet
   testé. Les contrôles de débordement restent actifs. Les temps mesurés
   combinent ces changements et la sélection. Ils ne mesurent pas la
   sélection isolément.
5. Le pilote injecte une erreur de comptabilisation des placements
   géométriques et une erreur d’en-tête WAV dans les copies. Le premier
   défaut fait échouer deux tests, le second un test. Les deux campagnes
   retrouvent tous ces échecs avec la sélection et la suite complète.
   Aucun écart n’a été observé pour les témoins valides et fautifs.

Cette expérience concerne deux fonctions couvertes. Un changement de
signature, de configuration ou de dépendance peut imposer un retour à la
suite complète. Les tests ignorés, d’intégration et des consommateurs
restent à exécuter séparément. Le service résident ne mesure pas le coût
d’un démarrage à froid de `daily`.

## Choix du calculateur

Sur le contrat de géométrie d’Osage, les [données de calibration](calibration-2.0.json)
portent sur 262 147 paires, une chauffe et cinq passages chronométrés.
Les temps incluent le conditionnement des données, les transferts
éventuels et les contrôles sur l’hôte. L’ordre des variantes change à
chaque passage.

| Politique | Choix | Médiane choisie | GPU |
| --- | --- | ---: | --- |
| `adaptive` | `tiled`, blocs de 512 paires | 2,95 ms | Écart avec la référence f64 |
| `adaptive-f32` | `parallel-tiled`, blocs répartis sur plusieurs cœurs | 6,91 ms | 34,17 ms |

Ces calibrations sont indépendantes. En exécution forcée sur l’Iris Xe,
l’erreur relative maximale observée est de 2,03 × 10⁻⁷. Le choix strict
exige une identité bit à bit. Avec le flux de trois petits lots ci-dessous,
les valeurs sont exactes et le deuxième lot réutilise le pipeline et
les tampons. Le troisième lot change de taille et les recrée.

```sh
cargo build --locked --release --features gpu
t=target/release/trame
f=../osage/crates/osage-geometry/view.trame
for mode in adaptive adaptive-f32 gpu; do
  "$t" profile "$f" retained_threshold 262147 "$mode"
done
printf '%s\n' '[[12,4],[12,3]]' '[[8,2],[9,3]]' '[[6,2]]' |
  "$t" stream examples/geometry.trame retained gpu
```

## Compilation et outils

La [suite d’imports](../tests/imports.rs) utilise deux racines de projet
et un même cache privé. Le deuxième projet compile zéro objet de fonction supplémentaire.
Une modification du corps importé recompile uniquement `pick` pour le
contrat ou `adjust[Num]` pour l’application. Les appelants sont réutilisés.
Une répétition identique évite aussi la liaison.

Les [tests natifs](../tests/app.rs) compilent avec un chemin de recherche
limité à GCC et ld puis lancent les exécutables statiques sans environnement.
Sur les trois exemples numériques, 84 appels purs concordent avec
l’interpréteur. Les [clients C et Rust](../tests/eco.rs) utilisent la
même archive. Les [tests de Cadence](../tests/cadence.rs) comparent les
rapports, les erreurs, le seuil et le refus d’écraser un fichier existant.

```sh
cargo fmt --all --check
cargo clippy --frozen --all-features --all-targets -- -D warnings
cargo test --frozen --all-targets -- --include-ignored --test-threads=2
cargo test --frozen --doc
target/release/trame validate examples --native
target/release/trame validate apps/cadence --native
export TRAME_EXE="$PWD/target/release/trame"
for app in examples/budget.trame apps/cadence/main.trame; do
  nvim --clean --headless "$app" -c 'luafile scripts/check_editor.lua'
done
```

Les commandes avec tests ignorés incluent l’essai séparé de l’export
LLVM avec Clang. Les vérifications de Cadence en mode éditeur, MCP et
`validate` restent statiques pour éviter d’exécuter des entrées-sorties
pendant la revue. Le [guide pratique](guide-2.0.md) détaille les
commandes de développement et les limites de chaque mode.

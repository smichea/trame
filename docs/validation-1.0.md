# Validation de Trame 1.0

Campagne locale du 28 décembre 2026 sur un Intel Core i5-1335U sous Linux
x86-64, Rust 1.99.0, Clang 23.1.3 et Intel Iris Xe. La machine effectuait
d’autres compilations. Les [échantillons bruts](mesures-1.0.json) montrent
les écarts entre passages. Le code correspond à la
[révision 940683e](https://github.com/smichea/trame/commit/940683e82484b5b4b7ce3393345d3005ae6a6efc).
Le [guide](guide.md) précise les prérequis et le périmètre des commandes.

## Durée de validation après une modification

Le pilote travaille sur des copies temporaires de deux bibliothèques
d’Osage. Il mesure le délai de réponse complet, compilation comprise,
après trois changements de corps équivalents par stratégie. La référence
de couverture est acquise une fois, avant les mesures. Chaque édition
invalide le binaire de test. Chaque stratégie rencontre une fois chacune
des trois variantes. Cargo utilise le profil de test avec `opt-level=2`
et un seul fil pour l’exécution des tests.

| Bibliothèque et fonction | Tests retenus | Trame `quick` | Cargo complet |
| --- | ---: | ---: | ---: |
| Géométrie, `resident_bytes` | 2 sur 13 | 2,84 s | 2,47 s |
| Analyse audio, `pcm16` | 1 sur 76 | 28,69 s | 43,66 s |

La médiane diminue de 34 % sur l’audio et augmente de 15 % sur la
géométrie. Dans cette petite suite, le surcoût de la sélection et de
la préparation du binaire peut dépasser le temps des
tests écartés. Ces médianes de trois passages sous charge ne suffisent
pas pour établir un gain stable sur une autre machine.

La première modification valide et une modification fautive sont aussi
soumises à `qualify`, qui rejoue ensuite tous les tests unitaires actifs
avec Cargo. L’omission des descripteurs dans le calcul de mémoire a fait
échouer deux tests. La corruption de la signature WAV en a fait échouer
un. La sélection a retrouvé les trois échecs sans divergence constatée.
Ces deux erreurs ne couvrent pas tous les changements possibles.
Conserver la suite complète des projets en intégration continue.

## Relances sans nouvelle édition

Après la première qualification, le service garde le binaire privé et
relance les tests à chaque requête. La comparaison entre `quick` et
`full` isole l’effet de la sélection sur ce binaire. La colonne Cargo
comprend aussi le lancement de Cargo. L’ordre des trois modes tourne
sur cinq passages par mode. Les temps sont les médianes.

| Bibliothèque | Sélection résidente | Suite résidente | Cargo complet |
| --- | ---: | ---: | ---: |
| Géométrie | 6,47 ms | 9,60 ms | 96,18 ms |
| Analyse audio | 14,55 ms | 15,94 s | 18,52 s |

## Couverture et mutations Rust

L’audit d’`osage-geometry` a observé 42 des 44 issues instrumentées
des conditions et de leurs opérandes avec les 13 tests actifs. Huit
mutations de comparaison sur dix ont déclenché des échecs. Les deux
survivantes, aux lignes 167 et 183 de `indexed.rs`, modifient une garde
sur le nombre d’indices ou de sommets produits.
Pour les analyser, vérifier le cas d’un élément excédentaire exactement
à la limite du tampon. Le contrôle final de la longueur peut masquer
l’effet de la mutation.
Les sondes portent sur les décisions prises en charge par `audit`.
Elles ne mesurent pas tous les chemins du programme.

Sur deux autres paquets, Trame a construit les index et produit les
rapports HTML hors ligne. L’index de `osage-procedural` contient
98 symboles et suit 69 fichiers. Celui de `osage-render` contient
401 symboles et suit 137 fichiers. Leurs suites complètes et celles
des autres paquets d’Osage n’ont pas été exécutées dans cette campagne.

## Compilation incrémentale

Les deux premières lignes incluent le lancement de Trame et l’accès au
cache. La première utilise à chaque fois un nouveau chemin source avec
un contenu identique. Les deux dernières mesurent la mise à jour du
module typé dans le service résident, communication JSON comprise.
Chaque expérience compte 31 passages.

| Expérience | Médiane | p95 |
| --- | ---: | ---: |
| Première génération de Rust pour `view.trame` | 5,141 ms | 14,669 ms |
| Nouvelle commande avec cache | 4,956 ms | 7,389 ms |
| Modification de `retained_threshold` dans le service | 0,172 ms | 0,278 ms |
| Modification de `pick_500` parmi 1 000 fonctions | 3,224 ms | 3,440 ms |

Une seule déclaration a été revérifiée par mise à jour résidente.
Les deux modules ont respectivement réutilisé 14 et 1 000 déclarations.
Ce temps exclut la production d’objets, l’édition de liens et rustc.

Pour contrôler l’invalidation native, un second essai travaille sur une
copie des fonctions de `budget.trame` sans les exemples de résultat.
À froid, `remaining` et `frame` sont compilées. À code identique, la
liaison est évitée. Après remplacement du calcul de `remaining` par
le plafond initial, cette seule fonction est recompilée puis le programme
est relié. Pour les entrées 12 000 et 4 300, le résultat de l’exécutable
statique passe bien de 7 700 à 12 000.

## Choix du CPU et du GPU

Le test de fonctionnement sur Iris Xe utilise la construction de
développement avec `--features gpu` et 262 147 paires d’entrées de
`retained_threshold`. Le GPU en `f32` a atteint un écart relatif maximal
de 2,03 × 10⁻⁷. La politique stricte `adaptive` l’a écarté et a choisi AVX.
Avec `adaptive-f32`, le GPU est admissible. Le CPU scalaire a obtenu la
meilleure médiane des cinq essais par variante, préparation et contrôles
compris. La charge du poste a beaucoup varié. Pour choisir une variante
en production, refaire le profil en mode `release` sur les données et le
matériel visés.

## Contrats, exécutables et éditeur

- Les 42 tests Rust de Trame ont réussi, y compris ceux qui utilisent
  Clang et les outils LLVM. Ils vérifient notamment le refus des contrats
  contradictoires, des exemples faux et des sorties générées obsolètes.
- Sur les trois modules d’exemple, les 84 appels purs comparés avec
  l’interpréteur ont donné le même résultat en natif, y compris les
  absences de résultat. Les lectures d’environnement ont été exclues.
- Un manifeste temporaire contenant le contrat `view.trame` d’Osage et
  son fichier `contracts.rs` a confirmé la conformité du Rust généré
  et 11 autres appels natifs. Un exécutable statique de
  `retained_threshold` a renvoyé `3` pour `12 4` avec un environnement vide.
- Neovim 0.12.6 a connecté le serveur LSP, arrêté le calcul sur un point
  d’arrêt, affiché les variables et terminé le calcul pas à pas. Le
  script contrôle aussi les panneaux de vérification, profilage et
  contexte. Les tests de protocole vérifient les outils MCP localement.
- Sur une bibliothèque de contrôle, le mode `smart` a exécuté un seul
  des deux tests après modification, puis les trois tests après ajout
  d’un test sans réenregistrement de la couverture.

## Reproduire

Depuis la racine du dépôt, après installation des outils du
[guide](guide.md). Les commandes portant sur `examples` et les tests
de Trame s’exécutent indépendamment d’Osage.

```sh
cargo fetch --locked
cargo fmt --all --check
cargo clippy --frozen --all-features --all-targets -- -D warnings
cargo test --frozen --all-targets -- --include-ignored --test-threads=2
cargo test --frozen --doc
cargo build --frozen --release
t=target/release/trame
$t validate examples --native
TRAME_EXE="$PWD/$t" nvim --headless --clean -n examples/budget.trame \
  -c 'luafile scripts/check_editor.lua'
python3 scripts/measure.py --samples 31
```

Le pilote audio demande `crates/osage-sound-analysis`. Le contrat et la
bibliothèque `crates/osage-geometry` proviennent du chantier local Osage.
Ils peuvent manquer dans une copie publique. Le script s’arrête si les
fragments à modifier ne correspondent plus aux sources attendues.

```sh
python3 scripts/validate.py ../osage --samples 5 --package osage-sound-analysis
python3 scripts/validate.py ../osage --samples 5 --package osage-geometry
f=../osage/crates/osage-geometry/view.trame
python3 scripts/measure.py --samples 31 --source "$f"
target/release/trame audit ../osage osage-geometry 10
cargo build --frozen --features gpu
for mode in adaptive-f32 adaptive gpu; do
  target/debug/trame profile "$f" retained_threshold 262147 "$mode"
done
```

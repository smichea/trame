# Trame

Trame 2.1 permet d’écrire des applications en ligne de commande, de compiler
des calculs avec des contrats vérifiés et de choisir les tests Rust à
relancer après une modification.

## Essayer une application

Depuis la racine du dépôt sous Linux x86-64, avec Rust stable et Cargo,
exécuter [Cadence](apps/cadence/main.trame). Cette application écrite en
Trame lit un CSV, calcule les médianes de chaque cas et produit un rapport
Markdown. Le dernier argument fixe le gain minimal attendu en pourcentage.

```sh
cargo build --locked --release
t=target/release/trame
$t doctor
$t app run apps/cadence/main.trame docs/editions-2.0.csv - 80
```

Sur les [mesures fournies](docs/editions-2.0.csv), la somme des médianes
de validation après édition passe de **10,47 s à 1,26 s**, soit **87,97 %**
de temps gagné. Le gain atteint 67,95 % en géométrie et 90,48 % en audio.
Une [deuxième campagne](docs/editions-osage-2.0.csv) reprend les niveaux
d’optimisation d’Osage et mesure 88,13 % de gain global, avec 19,78 % en
géométrie et 91,58 % en audio. Cadence relit les résultats existants.
Le [protocole de validation](docs/validation-2.0.md) explique comment
reproduire ces mesures et ce qui entre dans le chronométrage.

Pour créer un exécutable autonome avec le backend Cranelift intégré,
installer les outils de liaison de l’hôte (`gcc`, `ld` et les bibliothèques
C statiques). La compilation du programme Trame se fait sans Clang.

```sh
mkdir -p .trame
target/release/trame app build apps/cadence/main.trame .trame/cadence --static
.trame/cadence apps/cadence/sample.csv - 80
```

Le [guide pratique de Trame 2.0](docs/guide-2.0.md) présente la syntaxe,
les modules et le travail quotidien sur un projet Rust.

## Créer un premier contrat numérique

```sh
t=target/release/trame
$t init .trame-demo
$t validate .trame-demo
f=.trame-demo/main.trame
$t run "$f" retained 12 4
$t run "$f" guarded 12 0
$t verify "$f" .trame-demo/observations.json
$t build "$f"
$t build "$f"
$t replay "$f" .trame-demo/observations.json
$t inspect "$f" Pixels
$t report "$f" > .trame-demo/rapport.html
xdg-open "$PWD/.trame-demo/rapport.html"
```

Le premier calcul donne `3`. Le second renvoie `none` car son diviseur
n’atteint pas le minimum requis. Au deuxième `build`, les déclarations
sont réutilisées et le fichier Rust conserve son horodatage. `init` exige
un répertoire neuf et `verify` refuse d’écraser un fichier de rejeu.
On peut aussi lancer directement `$t verify examples/geometry.trame`.

| Besoin | Point de départ |
| --- | --- |
| Compiler une application, partager des objets et appeler du code depuis Rust ou C | [Guide de la version 2.0](docs/guide-2.0.md) |
| Comprendre le graphe et vérifier une proposition de code | [Éditeur et outils IA](docs/guide-2.0.md#17-édition-et-assistance-par-ia) |
| Décrire une unité, un intervalle, une précondition ou un effet | [Langage et exemples](docs/langage.md) |
| Développer en continu, configurer un éditeur ou interroger le graphe | [Environnement](docs/environnement.md) |
| Suivre toutes les bibliothèques et tous les exécutables Rust d’un espace Cargo | [Campagnes multi-paquets 2.1](docs/workspace.md) |
| Comparer les tests proposés à tous les tests unitaires actifs | [Sélection vérifiée](#sélection-vérifiée) |
| Choisir une variante CPU, générer LLVM ou tester le GPU | [Calcul numérique](docs/environnement.md#calcul-numérique) |
| Reproduire les campagnes de validation | [Mesures 2.0](docs/validation-2.0.md), [mesures 1.0](docs/validation-1.0.md) et [référence 0.2](docs/validation.md) |

## Développer et livrer un programme

Les commandes suivantes vérifient les trois modules numériques du
manifeste d’exemple puis construisent un programme natif. Pour la liaison
statique, ajouter l’option `--static` à la commande `native`.

```sh
t=target/release/trame
$t validate examples --native
mkdir -p .trame
$t native examples/budget.trame frame .trame/frame
.trame/frame 12000 4300
.trame/frame 100 101
$t edit examples/budget.trame
```

Le premier budget laisse 7 700 triangles. Le deuxième dépasse le plafond,
le programme renvoie `none`. Dans Neovim, lancer
`:TrameDebug frame 12000 4300` puis F11 pour entrer dans le calcul.
Le [guide](docs/guide-2.0.md) décrit le service de tests Rust, la compilation
incrémentale, les variantes CPU et GPU, le débogueur et les outils MCP.

## Intégration Rust avec Osage

Avec un workspace configuré pour Trame, la commande
`target/release/trame daily ../osage check` vérifie les contrats de
géométrie et de durée audio, ainsi que leur traduction Rust.
Voir le [cycle de travail avec Osage](docs/guide-2.0.md#11-contrats-quotidiens-dans-osage).

Le pilote de géométrie nécessite une copie d’[Osage](https://github.com/smichea/osage)
qui contient `crates/osage-geometry/view.trame` et le Rust généré associé.
Ce paquet local peut manquer dans une copie publique d’Osage.
Les exemples Trame sont autonomes. Pour essayer la sélection sur
la seule bibliothèque audio, utiliser la commande suivante.

```sh
cargo build --locked --release
python3 scripts/validate.py ../osage --package osage-sound-analysis --samples 5
```

Avec les dépendances dans le cache Cargo, lancer depuis ce dossier sous Linux.

```sh
cargo build --frozen
mkdir -p .trame
t=target/debug/trame
$t graph ../osage > .trame/osage.json
$t plan .trame/osage.json crates/osage-geometry/src/detail.rs
$t check ../osage/crates/osage-geometry/view.trame ../osage/crates/osage-geometry/src/contracts.rs
```

Pour exécuter le pilote complet avec la copie voisine d'Osage, utiliser
Python 3, Git, Rust et les outils LLVM compatibles avec le LLVM de `rustc -vV`.
Le pilote écrit ses rapports dans le dossier passé à `--out`. Il applique
les mutations uniquement à une copie temporaire.

```sh
python3 scripts/check_osage.py ../osage --out .trame/complete --samples 9
python3 scripts/validate.py ../osage --trame target/debug/trame --samples 5
```

Le pilote vérifie le Rust généré, compare la sélection en direct et celle
du graphe sauvegardé, mesure la couverture, lance les tests du cœur,
injecte trois erreurs et chronomètre la recompilation et les tests après
des changements équivalents. Le seuil de régression de la médiane se règle
avec `--max-regression`, en pourcentage de la première mesure du dossier.

Le second pilote demande aussi le paquet `osage-sound-analysis`.
Par défaut, il mesure des exécutions répétées puis trois éditions
équivalentes par stratégie, compilation comprise. Les options
`--local --rounds 3` activent le profil local et portent le nombre
d’éditions à neuf par stratégie. Avec Python 3.11 ou plus récent, ajouter
`--osage-profiles` pour reprendre les niveaux d’optimisation d’Osage.
Les deux pilotes travaillent sur des copies pour les modifications
fautives.

## Les trois composantes

| Phase | Ce qui fonctionne | Comment le vérifier |
| --- | --- | --- |
| Méthode | Le paquet `osage-geometry` compile avec la seule bibliothèque standard. L'interface de `osage-procedural` réexporte les mêmes types. | Dans Osage, `cargo test --frozen -p osage-geometry --lib` |
| Outillage | Graphe JSON, sélection expliquée, couverture par test, historique et comparaison de temps | `trame graph`, `plan`, `test`, `cover`, `focus`, `bench`, `compare` |
| Langage | Contrats numériques vérifiés, programmes à blocs, génériques, tableaux et structures | `trame check`, `trame compile`, `trame app` et [référence du langage](docs/langage.md) |

## Choisir les tests

```sh
t=target/debug/trame
$t plan ../osage crates/osage-geometry/src/detail.rs
$t plan ../osage
$t test . src/graph.rs
```

Avec des chemins explicites, les donner relativement à la racine du
workspace. Sans chemin, Trame compare au dernier commit Git et inclut les
fichiers non suivis sauf ceux ignorés. Il faut un commit de référence dans
ce mode. `plan` affiche les dépendants transitifs et une chaîne explicative
par paquet. `test` lit le graphe actuel et exécute la commande Cargo.
Les instantanés JSON sont portables, sans chemins absolus, réservés à
l'analyse explicite. Les régénérer après modification des manifestes.

Le graphe est construit à partir de `cargo metadata --no-deps --frozen`.
Il conserve les arêtes locales optionnelles, de test, de compilation et
propres à une plateforme. La sélection est donc parfois plus large que
nécessaire. Une dépendance locale hors du workspace interrompt l'analyse.
Une entrée inconnue, un manifeste, le fichier de verrouillage ou un
script `build.rs` sélectionne tout le workspace. Les lectures implicites
entre paquets, les générateurs externes, les configurations de features
et les clients non Rust nécessitent encore des vérifications séparées.
Garder les suites complètes en intégration continue.

## Couverture par test

```sh
t=target/debug/trame
$t cover ../osage osage-geometry > .trame/coverage.json
$t focus .trame/coverage.json crates/osage-geometry/src/detail.rs 150
```

`cover` recompile la bibliothèque de test dans un dossier temporaire avec
`-C instrument-coverage`. Il exécute les tests unitaires actifs séparément
et lit les profils avec `llvm-profdata` et `llvm-cov`. Un échec interrompt
la collecte. Les fichiers de tests sont visibles dans le rapport. La
couverture porte sur les lignes instrumentées, avec les options Cargo
par défaut. Elle ne mesure ni les branches ni la qualité des assertions.

`focus` propose une commande pour les tests qui atteignaient la ligne.
Si elle est inconnue, il propose la bibliothèque entière. Les numéros
de lignes peuvent changer. Refaire la mesure sur la révision à étudier.
Ces informations historiques servent à ordonner les tests. La commande
`test` ne supprime aucun paquet à partir d'une absence de couverture.

## Sélection vérifiée

```sh
mkdir -p .trame
t=target/release/trame
$t index ../osage osage-geometry > .trame/symboles.json
$t record ../osage osage-geometry .trame/reference.json
# Après une modification dans la bibliothèque
$t affected ../osage .trame/reference.json
$t qualify ../osage .trame/reference.json
$t report .trame/reference.json > .trame/rapport.html
```

`record` associe l’index Rust, les empreintes des fichiers et les lignes
atteintes par chaque test. Conserver la référence dans un dossier
`.trame` ou en dehors des paquets suivis. Une modification de corps
engage les fonctions modifiées, leurs utilisateurs transitifs et les tests
observés sur leurs anciennes lignes. `priority` classe les tests selon
le nombre de corps modifiés qu’ils atteignaient directement. Les appels
qualifiés sont rapprochés du type quand il est connu. Les noms ambigus
peuvent ajouter plusieurs dépendances.

`quick` exécute seulement la proposition. `qualify` exécute aussi tous les
tests unitaires actifs de la bibliothèque et renvoie un statut d’échec
pour une régression, un échec manqué, une divergence des deux exécutions
ou des sources modifiées pendant les tests. Un changement de déclaration,
de dépendance, de fichier de ressources ou un corps sans couverture
entraîne un retour à toute la bibliothèque. La liste en cas de repli est
historique. L’exécution complète redécouvre les tests actuels.

Le graphe syntaxique n’effectue aucune expansion de macro ni résolution
complète de traits. Les entrées extérieures au paquet, l’environnement
des tests et les chemins générés peuvent changer sans laisser de trace
dans la couverture. Les tests ignorés, d’intégration, de documentation et
des paquets consommateurs sont hors du champ de `qualify`. Garder
`cargo test --workspace` en CI. Sur une suite courte, le coût d’analyse
peut dépasser le gain sur les tests.

## Surveiller les performances

Dans le dossier Osage, avec le dépôt Trame voisin déjà compilé.

```sh
cargo build --frozen --release -p osage-geometry --example plan_cost
t=../trame/target/debug/trame
$t bench ../trame/.trame/plan.jsonl plan-4096 11 20 -- target/release/examples/plan_cost
```

Chaque mesure inclut le démarrage du processus. Un passage de chauffe est
exclu. L'historique JSONL contient les échantillons en nanosecondes, la
médiane, le p95, la plateforme, la commande et la date. La première médiane
d'un cas reste sa référence. Un dépassement de 20 % dans cet exemple est
enregistré et entraîne un code de sortie non nul. Changer de cas quand le
matériel, les entrées ou les conditions changent. Les arguments sont
conservés en clair. Éviter les secrets dans les commandes.

Sur une machine partagée, conserver les deux exécutables et les comparer
par paires en alternant AB et BA, si possible sur le même processeur.

```sh
taskset -c 2 "$t" compare 24 20 -- ./avant --vs ./apres > comparaison.json
```

Le seuil porte ici sur la médiane des rapports après/avant. Le rapport donne
aussi les quartiles et les deux durées de chaque paire. Vérifier séparément
l'identité des résultats produits. Le chronomètre ne prouve pas l'équivalence.

## Vérifier Trame

```sh
cargo fmt --all --check
cargo clippy --frozen --all-targets --all-features -- -D warnings
cargo test --frozen -- --include-ignored --test-threads=1
```

La dernière commande inclut notamment les essais de liaison C et Rust,
de production d’exécutables statiques et de couverture LLVM. L’essai
d’export LLVM peut invoquer Clang séparément. Les commandes de test,
de couverture et de mesure exécutent du code local. Utiliser uniquement des
projets et des programmes de confiance. Voir [le bilan du pilote](docs/osage.md).

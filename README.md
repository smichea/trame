# Trame

Trame est un outil Rust pour raccourcir le délai entre une modification et un
résultat de test utile. Il relie un graphe de paquets Cargo, la couverture
observée par test, des mesures de temps et un petit langage de contrats
compilé vers Rust. Le premier cas réel est le choix du niveau de détail
géométrique dans [Osage](https://github.com/smichea/osage).

## Essai local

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
```

Le pilote vérifie le Rust généré, compare la sélection en direct et celle
du graphe sauvegardé, mesure la couverture, lance les tests du cœur,
injecte deux erreurs et chronomètre la recompilation et les tests après
des changements équivalents. Le seuil de régression de la médiane se règle
avec `--max-regression`, en pourcentage de la première mesure du dossier.

## Trois phases

| Phase | Ce qui fonctionne | Comment le vérifier |
| --- | --- | --- |
| Méthode | Le paquet `osage-geometry` compile avec la seule bibliothèque standard. L'interface de `osage-procedural` réexporte les mêmes types. | Dans Osage, `cargo test --frozen -p osage-geometry --lib` |
| Outillage | Graphe JSON, sélection expliquée, couverture par test, historique et comparaison de temps | `trame graph`, `plan`, `test`, `cover`, `focus`, `bench`, `compare` |
| Langage | Types numériques raffinés, constantes vérifiées, division sous contraintes et effet de lecture de l'environnement | `trame check`, `trame compile` et [référence du langage](docs/langage.md) |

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
cargo clippy --frozen --all-targets -- -D warnings
cargo test --frozen -- --include-ignored --test-threads=1
```

La dernière commande inclut le test LLVM optionnel. Les commandes de test,
de couverture et de mesure exécutent du code local. Utiliser uniquement des
projets et des programmes de confiance. Voir [le bilan du pilote](docs/osage.md).

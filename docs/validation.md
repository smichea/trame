# Validation de Trame 0.2

Campagne locale du 28 décembre 2026 sur un Intel Core i5-1335U sous Linux
x86-64, Rust 1.99.0, LLVM 23.1.1, GPU intégré Intel Iris Xe. La machine
était partagée avec d’autres compilations. Les [échantillons bruts](mesures-0.2.json)
permettent de distinguer les médianes de la dispersion. Le
[pilote initial](osage.md) conserve les mesures de la première version.

## État des huit axes

| Axe | Fonction livrée et vérifiée | Limite actuelle |
| --- | --- | --- |
| 1. Distribution | Dépôt public, CI sur chaque envoi, projet autonome, pilote Osage reproductible | Construction depuis les sources. La CI publique fonctionne sans la copie locale d’Osage. |
| 2. Dépendances | Graphe Cargo persistant, fonctions et méthodes, types, constantes, signatures, corps, empreintes des ressources et tests observés | Analyse Rust syntaxique, sans expansion des macros ni résolution complète des appels dynamiques |
| 3. Incrémentalité | Cache persistant par source, réutilisation par déclaration, compilateur résident, mise à jour transactionnelle, fichiers indépendants en parallèle | Les jetons et les clés sont relus. Pas de reliaison à chaud d’un processus Rust natif. |
| 4. Non-régression | Couverture LLVM par ligne et par test, retour à la suite complète, qualification, mutations et rejeu | Les issues de conditions et mutations automatiques portent sur Trame. La sélection Rust concerne les tests unitaires actifs d’une bibliothèque. |
| 5. Langage | Types nominaux, unités, bornes, structures et énumérations exportées, préconditions, postconditions, inférence de résultat et d’effet | Valeurs numériques copiables. Les génériques, les emprunts et les structures dynamiques restent dans Rust. |
| 6. Exécution | Variantes CPU en colonnes, AVX, parallélisme déterministe, exécution Vulkan optionnelle comparée au CPU | Lots binaires indépendants. Pas de sélection implicite du GPU ni de promesse de gain systématique. |
| 7. Compilateur | Représentation typée, interpréteur autonome, sorties Rust, LLVM et WGSL | LLVM couvre les fonctions numériques pures. WGSL couvre les noyaux binaires totaux. |
| 8. Environnement | CLI, serveur JSON, LSP testé dans Neovim, rapport HTML testé dans Chromium | Navigation limitée aux déclarations du fichier. Le rapport est un instantané local. |

## Boucle de développement

Sur 31 mesures du contrat `view.trame` d’Osage, les deux premières lignes
incluent le lancement du processus et la gestion du cache. Un build froid
utilise une nouvelle source identique et n’a encore aucune sortie.
Le cache du système de fichiers de la machine reste actif.

| Expérience | Médiane | p95 |
| --- | ---: | ---: |
| `build` sans entrée de cache | 8,468 ms | 29,221 ms |
| `build` identique avec cache sur disque | 7,308 ms | 29,283 ms |
| Modification d’un corps dans le service résident, 14 déclarations réutilisées | 0,222 ms | 0,583 ms |
| Modification d’une fonction parmi 1 000, module synthétique | 21,641 ms | 67,985 ms |

Le service reçoit tout le texte, vérifie les déclarations, met à jour
les opérations et répond en JSON. Le temps inclut la communication.
L’essai alterne une division et le renvoi du premier paramètre avec
une interface identique. Il mesure une mise à jour du programme Trame,
sans compilation de l’hôte Rust. Les repères de 100 ms pour une petite
édition et de 1 s pour un module sont atteints sur ces deux cas résidents.
Aucune réduction de moitié du coût d’une compilation Rust à froid n’est
établie par ces expériences.

## Sélection des tests d’Osage

Le graphe observé contient 62 paquets et désigne 10 consommateurs, paquet
modifié inclus, pour un changement de `detail.rs`. Le pilote vérifie
la conformité octet par octet du Rust généré, puis exécute les 13 tests
unitaires d’`osage-geometry`. Les 68 symboles indexés sont associés aux
lignes parcourues. Les 225 lignes instrumentées des trois fichiers Rust
de production et les 230 lignes instrumentées des deux fichiers de tests
sont atteintes. Cela ne garantit pas la détection de toutes les erreurs.

Trois modifications fautives ont été appliquées séparément dans une copie
temporaire. Pour chacune, `qualify` a comparé la sélection à l’exécution
de la bibliothèque entière.

| Faute | Tests sélectionnés | Échecs de référence | Échecs manqués |
| --- | ---: | ---: | ---: |
| Interdire une dépense égale au budget restant | 7 / 13 | 5 | 0 |
| Accepter une cible infinie en pixels | 12 / 13 | 2 | 0 |
| Omettre la taille des descripteurs dans la mémoire résidente | 2 / 13 | 2 | 0 |

La proposition cumule 21 tests sur 39, soit 46,2 % d’exécutions évitées
si on utilise `quick` seul. Le mode de qualification a réellement lancé
les 21 tests proposés **et** les 39 tests de référence. Un test séparé
fausse volontairement la couverture et vérifie que la qualification
signale l’échec manqué. Les trois fautes simulées restent un
échantillon insuffisant pour désactiver la suite de référence.

Sur neuf paires alternées après une modification équivalente déjà compilée,
`quick` prend **198 ms** en médiane et `cargo test --lib` **128 ms**.
Le coût fixe d’analyse dépasse ici le temps des tests évités. Pour cette
petite bibliothèque, privilégier la suite complète. L’objectif de 90 %
de tests évités reste ouvert. Une autre série de neuf éditions avec
recompilation, liaison et suite complète prend 1,545 s en médiane et
2,749 s au p95. L’effet de la charge de la machine est important.

## Mutation et précision numérique

Les sondes générées sur le contrat Osage couvrent les 10 issues des cinq
prédicats de domaine. Elles détectent six des huit mutations. L’ajout de
`case retained_threshold(12, 4) = 3` à la **copie** du contrat détecte
les deux substitutions arithmétiques restantes. Ces huit mutations
n’établissent aucun taux général de détection des mutants non équivalents.

Le profil CPU du calcul `retained_threshold` porte sur 262 147 couples
générés de façon déterministe. Tous les résultats AVX et parallèles ont
les mêmes bits que la référence scalaire Rust. Sur la dernière série
de neuf répétitions, les médianes sont de 2,613 ms en scalaire, 4,692 ms
en AVX et 6,290 ms en parallèle. Le sélecteur a retenu le scalaire.
Une première série moins chargée avait retenu AVX. Calibrer sur la
machine et avec la taille de lot visées.

Sur les mêmes entrées, la version WGSL en `f32` exécutée sur l’Intel Iris Xe
présente un écart relatif maximal de 2,03 × 10⁻⁷ face au calcul en `f64`.
La mesure unique de 181,7 ms inclut les transferts et la relecture sur
une construction de développement du pilote GPU. Son périmètre diffère
des mesures CPU optimisées. Elle valide l’exécution et la tolérance,
sans établir une accélération GPU.

## Reproduire

Depuis Trame, avec Cargo, Python 3, Clang et les outils LLVM compatibles
avec le compilateur Rust. Le composant `llvm-tools-preview` fournit
`llvm-cov` et `llvm-profdata`. Mettre leur dossier dans le `PATH`.

```sh
rustup component add llvm-tools-preview
export PATH="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin:$PATH"
cargo fetch --locked
cargo fmt --all --check
cargo clippy --frozen --all-targets --all-features -- -D warnings
cargo test --frozen --all-targets -- --include-ignored --test-threads=2
cargo test --frozen --doc
cargo build --frozen --release
python3 scripts/measure.py --samples 31
```

Avec le paquet pilote dans le dépôt voisin et ses dépendances en cache.

```sh
t=target/release/trame
f=../osage/crates/osage-geometry/view.trame
python3 scripts/measure.py --samples 31 --source "$f"
python3 scripts/check_osage.py ../osage --samples 9 --out .trame/validation --trame "$t"
$t profile "$f" retained_threshold 262147
xdg-open "$PWD/.trame/validation/report.html"
```

La commande GPU suivante demande un adaptateur Vulkan compatible.

```sh
cargo build --frozen --features gpu
target/debug/trame profile "$f" retained_threshold 262147 gpu
```

La suite complète de Trame a été exécutée, ainsi que celle de la
bibliothèque géométrique. La campagne ne couvre pas les 62 paquets
d’Osage, ni tous les matériels possibles.

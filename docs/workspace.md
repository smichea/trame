# Trame 2.1 et les espaces de travail Cargo

`daily` peut maintenant suivre toutes les bibliothèques et tous les
exécutables d’un espace Cargo. Le fichier `trame.workspace` placé à la
racine peut se limiter à une ligne.

```text
@workspace
```

Trame lit les membres et les dépendances locales dans `cargo metadata`.
Chaque nouveau membre apparaît dès le prochain contrôle. Les dépendances
locales hors de cet ensemble sont refusées. Sur un projet déjà équipé, les
lignes de contrat restent valables. Voici un exemple avec des entrées
partagées et un dossier de sortie volumineux.

```text
@workspace
@input spec/proto
@exclude tools/render/out
geometry view.trame src/contracts.rs
```

Les chemins de directives sont relatifs à la racine. Déclarer avec
`@input` tout fichier ou dossier lu depuis plusieurs paquets ou depuis
un script de construction hors du paquet. Réserver `@exclude` au
répertoire `out` directement sous un paquet, exclusivement pour les
sorties générées. Trame ignore déjà `target`, `.git` et `.trame`.
Les deux chemins d’un contrat sont relatifs au paquet indiqué. Leur
vérification reste systématique, même en ciblant un autre paquet.
Sans `@workspace`, le mode historique décrit dans le
[guide 2.0](guide-2.0.md) reste disponible.

## Préparer puis valider

Utiliser Rust stable et un fichier `Cargo.lock` à jour. Trame utilise
Cargo en mode `--frozen`. Préparer les dépendances et rendre les outils
LLVM de la chaîne Rust accessibles avant de mesurer la couverture.

```sh
cargo fetch --locked
rustup component add llvm-tools-preview
host=$(rustc -vV | sed -n 's/^host: //p')
export PATH="$(rustc --print sysroot)/lib/rustlib/$host/bin:$PATH"
trame daily . check
trame daily . status
trame daily . record
```

Enregistrer une référence sur une révision validée. La collecte compile
les tests des bibliothèques et des exécutables en une invocation Cargo,
puis lance chaque test actif avec son propre profil LLVM. Les paquets
sans test unitaire actif passent par `cargo test`. Le catalogue de
`target/trame/workspace` est remplacé seulement après succès et relecture
des entrées. Conserver ce dossier dans l’arbre de travail local.

Après une modification, contrôler la portée, itérer et comparer les
échecs avec ceux de la suite complète des cibles de test.

```sh
trame plan . crates/geometry/src/lib.rs
trame daily . local
trame daily . certify geometry
trame daily . full geometry
```

Chaque commande `daily` accepte une liste facultative de noms de paquets.
Cette liste est **exacte**. Inclure les consommateurs indiqués par le plan
ou laisser la liste vide pour couvrir tout l’espace. Un enregistrement
ciblé conserve les autres références. Les modes ont les effets suivants.

| Mode | Travail effectué |
| --- | --- |
| `check` | Inventaire Cargo et vérification des contrats et de leur code Rust généré. |
| `status` | État, stratégie et compteurs de la dernière référence de chaque paquet. |
| `record` | Construction de la carte test par test sur la révision de référence. |
| `local`, `quick` | Réutilisation des paquets inchangés et sélection sur les paquets modifiés ou sans référence. |
| `certify`, `qualify` | Exécution de la sélection puis de tous les tests actifs du même profil, y compris pour un paquet inchangé. |
| `full` | Une exécution de tous les tests actifs des cibles de test. |

## Interpréter le résultat

Le JSON distingue le nombre de membres `workspace` et le nombre examiné
`count`. Dans `packages`, `strategy` vaut `unrecorded`, `per-test` ou
`cargo`. Les compteurs de lignes de `coverage` portent sur les fichiers
vus par l’instrumentation de cette référence. Deux cibles peuvent couvrir
la même ligne. Les tests ignorés sont comptés séparément.

Pour chaque paquet exécuté, `tests.selected_run` inclut les tests
d’intégration actifs. `tests.total` donne la taille de l’ensemble actif.
Un identifiant comme `bin:demo::tests::read` conserve le type et le nom de
la cible. `compiled_only` signale une suite vide. En comparaison, `missed`
indique les échecs vus seulement au second passage et `unstable` ceux vus
seulement au premier. Tout échec entraîne un code de sortie non nul.

Une modification de dépendance, de configuration, de signature ou de
l’ensemble des tests, une référence absente ou un corps sans couverture
élargit la sélection. Les noms ambigus peuvent ajouter des tests. La
couverture est une observation d’exécutions antérieures. Conserver les
contrôles Cargo du projet, en particulier les doctests, les variantes de
fonctionnalités, les plates-formes et les tests à lanceur personnalisé.
Les entrées externes non déclarées et l’état des services échappent au
graphe.

Par défaut, `record` ajoute `-C instrument-coverage` à `RUSTFLAGS`.
Pour limiter le coût sur un grand espace, `TRAME_COVERAGE_WRAPPER` peut
désigner un `RUSTC_WORKSPACE_WRAPPER` qui instrumente les compilations
`--test`. Déclarer ce script avec `@input`. La variable `TRAME_DEP_OPT`
accepte les niveaux de 0 à 3 pour les dépendances du profil de test.
Garder les mêmes réglages entre les commandes.

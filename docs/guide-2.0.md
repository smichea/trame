# Guide pratique de Trame 2.0

Pour un premier essai, lancer [Cadence](#20-utiliser-cadence). Pour brancher
Trame sur un workspace Rust, commencer par les
[contrats quotidiens](#11-contrats-quotidiens-dans-osage). Les exemples
ci-dessous partent de la racine du dépôt Trame, sous Linux x86-64.

## Préparer le poste

```sh
cargo build --locked --release
t=target/release/trame
$t --version
$t doctor
```

Rust stable et Cargo construisent le compilateur et sa bibliothèque
d’exécution. `doctor` indique les outils disponibles dans le `PATH` et
les options compilées. Pour installer la commande `trame` dans le
répertoire Cargo de l’utilisateur, exécuter `cargo install --locked --path .`.

| Usage | Prérequis supplémentaires |
| --- | --- |
| Construire un exécutable Trame | `gcc` et `ld` pour la liaison, bibliothèques C de l’hôte |
| Lier avec `--static` | Archives statiques des bibliothèques système |
| Exporter une bibliothèque Rust et C | `ar` |
| Mesurer la couverture Rust | `llvm-cov` et `llvm-profdata` compatibles avec `rustc -vV` |
| Éditer avec `trame edit` | Neovim, testé avec la version 0.12.6 |
| Exécuter un calcul sur GPU | Option Cargo `--features gpu` et pilote Vulkan |

Avec rustup, utiliser les outils de couverture de la chaîne active en
les plaçant en tête du `PATH` dans le terminal courant.

```sh
rustup component add llvm-tools-preview
host=$(rustc -vV | sed -n 's/^host: //p')
export PATH="$(rustc --print sysroot)/lib/rustlib/$host/bin:$PATH"
```

Exécuter les programmes et suites de tests de projets de confiance.
Les applications peuvent lire et écrire des fichiers.

## 1.1 Contrats quotidiens dans Osage

Le fichier `trame.workspace` à la racine du workspace associe chaque
bibliothèque Cargo à un contrat numérique et au Rust généré.
Les deux chemins sont relatifs au dossier du paquet. Voici le contenu
utile de la configuration locale d’Osage.

```text
osage-geometry view.trame src/contracts.rs
osage-sound-analysis duration.trame src/duration.rs
```

Les sources générées restent utilisables par Cargo sans installer Trame.
La commande `check` vérifie les assertions et compare les fichiers Rust à
la traduction attendue après résolution des imports. Une divergence
interrompt la validation.
Avec une copie voisine d’Osage contenant ces fichiers et les dépendances
Cargo déjà disponibles, enregistrer une révision saine.

```sh
t=target/release/trame
$t daily ../osage check
$t daily ../osage record
```

Les références sous `target/trame/<paquet>.json` dans Osage contiennent
les empreintes, le graphe Rust et la couverture par test. Après une édition
de code Rust, exécuter les deux étapes suivantes.

```sh
target/release/trame daily ../osage local
target/release/trame daily ../osage certify
```

Dans la copie d’Osage équipée du script `tools/trame`, les raccourcis
équivalents depuis sa racine sont `tools/trame local` et
`tools/trame certify`. La variable `TRAME_EXE` choisit le binaire.

## 1.2 Sélection des tests après édition

Chaque mode de `daily` commence par contrôler les contrats.
`quick` et `local` sautent les bibliothèques inchangées depuis `record`.
Dans ce cas, le rapport indique `unchanged: true` et zéro test exécuté.

| Mode | Travail demandé sur chaque bibliothèque |
| --- | --- |
| `quick` | Lancer les tests sélectionnés avec le profil de test habituel |
| `qualify` | Comparer les échecs de cette sélection avec ceux de la suite Cargo |
| `local` | Employer un profil incrémental allégé pour les petites sélections |
| `certify` | Comparer les échecs du parcours local avec ceux de la suite Cargo habituelle |
| `full` | Exécuter tous les tests unitaires actifs, même sans référence enregistrée |

Le profil local du paquet utilise `opt-level=0`, `debug=0` et
`incremental=true` dans `target/trame/local`. Les contrôles de dépassement
d’entiers conservent leur configuration. Si la sélection est vide, si son
coût estimé atteint 75 % du total ou si l’analyse requiert un repli,
`local` exécute la suite de la bibliothèque avec le profil Cargo habituel.
Un changement de signature, de dépendance ou du fichier `Cargo.lock`
peut déclencher ce repli.

Pour enchaîner des modifications dans une même bibliothèque, garder
`test-server` ouvert. Il reçoit une requête JSON par ligne. On peut
réutiliser la référence de `daily record`.

```sh
t=target/release/trame
ref=../osage/target/trame/osage-geometry.json
$t test-server ../osage "$ref" <<'REQUESTS'
{"id":1,"op":"local"}
{"id":2,"op":"certify"}
REQUESTS
```

Contrôler `ok` dans chaque réponse. `reused` indique le réemploi de
l’exécutable de test. Chaque demande relance les tests retenus.
`missed` identifie les échecs manqués, `unstable` les échecs observés
uniquement dans la sélection. Examiner tout écart avant de refaire
`record`. Garder les tests d’intégration, de documentation et des
paquets consommateurs en CI. Les [mesures 2.0](validation-2.0.md)
portent sur des éditions de corps de fonctions connues avec le serveur
résident, compilation comprise. Elles ne prédisent pas le délai d’un
nouveau projet ou d’une compilation à froid.

## 1.3 Modules et objets partagés

Une directive `use "metrics.trame"` sur sa propre ligne importe un fichier
relatif au module courant. Tous les chemins résolus doivent rester dans
le dossier de l’entrée ou ses sous-dossiers. Trame charge les dépendances
avant leurs utilisateurs, déduplique les chemins canoniques et refuse les
cycles. Les noms partagent une portée globale.

```sh
t=target/release/trame
$t modules apps/cadence/main.trame
mkdir -p .trame
$t app build apps/cadence/main.trame .trame/cadence
$t app build apps/cadence/main.trame .trame/cadence
```

`modules` liste les empreintes des fichiers, les imports et les modules
standard. Au second passage identique, la réponse indique
`compiled: []`, les spécialisations dans `reused` et `linked: false`.
Le cache d’objets par contenu est commun aux projets d’un même utilisateur
sous `$XDG_CACHE_HOME/trame` ou `$HOME/.cache/trame`. Une modification
interne à une fonction peut réutiliser les objets de ses appelants
tout en refaisant la liaison. Conserver ce cache privé.

Pour les contrats numériques, `objects` produit les objets des fonctions
pures requises par le point d’entrée. `build` génère le module Rust
et réutilise les déclarations vérifiées.

```sh
target/release/trame objects examples/budget.trame frame
target/release/trame build examples/budget.trame
```

## 1.4 Choix CPU et GPU

Les lots traitent une fonction numérique totale à deux arguments avec
une opération arithmétique dans l’ordre des paramètres. Les deux modes
adaptatifs fonctionnent aussi avec une construction CPU seule.

```sh
cargo build --locked --release --features gpu
t=target/release/trame
f=examples/geometry.trame
$t profile "$f" retained 262147 adaptive
$t profile "$f" retained 262147 adaptive-f32
printf '%s\n' '[[12,4],[12,3]]' '[[8,2],[9,3]]' | $t stream "$f" retained adaptive
```

Trame compare le calcul scalaire, les instructions SIMD AVX disponibles,
le multicœur, la lecture directe des paires et leur traitement par blocs
de 512 paires, sur un ou plusieurs fils. Le GPU entre dans la comparaison
si la construction et le pilote le permettent. Le champ `calibration`
indique les temps et les causes d’exclusion. Le choix repose sur la
médiane de cinq passages après chauffe. Le temps inclut la mise en forme
des données, les transferts éventuels et les contrôles numériques.

`adaptive` exige des résultats identiques bit à bit à la référence
`f64`. `adaptive-f32` accepte aussi le GPU dans les limites du
[contrôle de précision](environnement.md#gpu-facultatif). Chaque lot
est vérifié. Un échec du chemin choisi entraîne un repli scalaire.
`profile` recalcule les temps avec des données synthétiques.
`batch` et `stream` peuvent réutiliser le choix pour le même noyau,
la même politique et la même taille sur la machine. `stream` accepte un
tableau JSON par ligne. En mode `gpu`, le champ `gpu_reused` indique
le réemploi du périphérique, du pipeline et des tampons du dernier
noyau GPU de même taille. Vérifier le champ `error` de chaque réponse.

## 1.5 Programmes à blocs

Un fichier `.trame` peut contenir des [contrats numériques](langage.md)
ou un programme à blocs. Dans un programme, définir `fn main()` sans
arguments ni valeur de retour. L’exemple suivant associe un nom à un
tableau de durées et calcule une médiane sans modifier la copie initiale.

```sh
mkdir -p .trame
cat > .trame/durees.trame <<'TRAME'
use "std:stats"
struct Serie<T> { nom: Text, mesures: Array<T> }

fn taille<T>(s: Serie<T>) -> Num { len(s.mesures) }

fn main() {
    let mut xs: Array<Num> = [];
    for x in [9, 3, 5] { push(xs, x); }
    let s = Serie { nom: "Compilation", mesures: xs };
    xs[0] = 1;
    check(taille(s) == 3);
    check(median(xs) == 3);
    print(s.nom + " = " + show(median(s.mesures)) + " ms");
}
TRAME
target/release/trame app check .trame/durees.trame
target/release/trame app run .trame/durees.trame
```

Le résultat est `Compilation = 5 ms`. Les valeurs composées partagent
leur stockage par comptage de références. Lors de l’écriture de `xs[0]`,
la copie à l’écriture préserve le tableau déjà associé à `s`. La mémoire
se libère avec la dernière référence.

- Les types scalaires sont `Num` (nombre fini en double précision),
  `Bool` et `Text`. Les éléments d’un `Array<T>` ont un type commun.
  Un tableau vide exige une annotation.
- `let` crée une liaison immuable. `let mut` autorise la réaffectation,
  `push` et la mise à jour par indice. Les indices entiers commencent à
  zéro. Un indice hors limites ou un résultat non fini interrompt le calcul.
- Les champs d’une structure se fournissent dans l’ordre déclaré. Les
  paramètres génériques se déduisent des valeurs. Le compilateur spécialise
  les fonctions appelées pour les types rencontrés. Une structure ne
  peut se contenir directement par valeur. Pour un arbre, employer par
  exemple un champ `enfants: Array<Noeud>` dans `Noeud`.
- La dernière expression sans point-virgule donne la valeur d’un bloc.
  `if` et `else` doivent fournir le même type. `for` parcourt les valeurs
  du tableau initial et `while` évalue une condition booléenne.
- `args()` donne les arguments du programme et `lines()` lit les lignes
  sur l’entrée standard. `read` charge un fichier texte. `write` crée
  un nouveau fichier et refuse d’écraser un fichier existant.
  `check` vérifie une condition et `fail` arrête le programme avec un message.

Voir aussi [l’exemple de structures et de tableaux](../examples/collections.trame)
et [le calcul des indicateurs de Cadence](../apps/cadence/metrics.trame).

## 1.6 Exécutables natifs

```sh
t=target/release/trame
mkdir -p .trame
$t native examples/budget.trame frame .trame/frame --static
.trame/frame 12000 4300
.trame/frame 100 101
$t app build apps/cadence/main.trame .trame/cadence --static
.trame/cadence --help
```

Les deux calculs de budget renvoient `7700` et `none`. Une précondition
non satisfaite donne `none`. Pour une application à blocs,
`native SOURCE main SORTIE` équivaut à `app build SOURCE SORTIE`.

Cranelift produit des objets ELF Linux x86-64. Il compile les opérations
des fonctions numériques pures, les appels et les branchements des
applications. Les opérations sur les valeurs des applications utilisent
la bibliothèque d’exécution intégrée à Trame. La liaison passe par
`gcc` et `ld`. La construction d’un programme Trame ne demande ni Clang
ni rustc. Sans `--static`, l’exécutable dépend des bibliothèques dynamiques
de l’hôte. Une sortie étrangère ou modifiée est refusée. Les métadonnées
des exécutables se trouvent sous `.trame/native` dans le dossier de sortie.

## 1.7 Édition et assistance par IA

```sh
t=target/release/trame
$t context apps/cadence/main.trame gain
$t edit examples/budget.trame
```

Dans Neovim, `:TrameContext remaining` affiche les dépendances
et l’impact d’une modification. F6 vérifie les contrats ou contrôle
statiquement l’application. Sur le contrat de budget, lancer
`:TrameDebug frame 12000 4300`, puis F11 pour entrer dans l’appel
et F5 pour finir. `:TrameProfile frame 12000 4300` mesure les étapes de
l’interpréteur numérique. Le débogage pas à pas et ce profilage visent
les contrats. Quitter avec `:qa`.

Pour connecter un assistant compatible MCP sur l’entrée et la sortie
standard, configurer dans le client le chemin du binaire et celui du
fichier à examiner. Exemple pour un client utilisant `mcpServers`.

```json
{
  "mcpServers": {
    "trame": {
      "command": "/chemin/trame/target/release/trame",
      "args": ["mcp", "/chemin/trame/examples/geometry.trame"]
    }
  }
}
```

| Outil MCP | Résultat |
| --- | --- |
| `trame_context` | Déclarations, dépendances, impact et empreinte `digest` |
| `trame_verify` | Vérification des contrats ou compilation statique de l’application |
| `trame_run` | Évaluation d’une fonction numérique pure |
| `trame_propose` | Proposition vérifiée et liste des déclarations affectées |

Le serveur travaille sur une copie chargée au démarrage. Il reste en
lecture seule, sans accès aux effets `env` ni exécution des entrées et
sorties d’une application. Redémarrer le serveur après édition.
Le client fournit le modèle éventuel et reçoit du code source. Vérifier
sa politique de confidentialité avant de lui transmettre le projet.

### Générer et relire des tests avant application

Cette démonstration utilise `jq` et une copie de travail. Elle transforme
les observations d’une fonction pure en déclarations `case`.

```sh
t=target/release/trame
d=$(mktemp -d)
f="$d/geometry.trame"
cp examples/geometry.trame "$f"
$t context "$f" retained |
  jq '{base: .digest, action: "cases", name: "retained"}' > "$d/edit.json"
$t propose "$f" "$d/edit.json" > "$d/preview.json"
jq '{generated, impacted, verified, digest}' "$d/preview.json"
jq -r .candidate "$d/preview.json"
```

Examiner le candidat. Une observation ancienne peut reproduire une erreur.
Après accord, dans le même terminal, appliquer la proposition à la copie.

```sh
$t apply "$f" "$d/edit.json" "$(jq -r .digest "$d/preview.json")"
$t verify "$f"
```

Les actions `insert` et `replace` acceptent un champ `code` contenant
une seule déclaration du nom demandé. La proposition porte sur le fichier
d’entrée. Les déclarations importées restent en lecture seule. Trame
vérifie le graphe résolu et rejoue les observations numériques précédentes.
Pour une application, il contrôle les types sans lancer le programme.
Une base périmée, une dépendance modifiée ou une empreinte d’approbation
différente interrompt `apply`.

## 1.8 Paquets et bibliothèques

| Import | Fonctions disponibles |
| --- | --- |
| [`use "std:collections"`](../std/collections.trame) | `first`, `last`, `empty`, `contains_text` pour les programmes à blocs |
| [`use "std:stats"`](../std/stats.trame) | `sum`, `mean`, `sorted`, `median` sur des tableaux de nombres |
| [`use "std:units"`](../std/units.trame) | Contrat numérique `elapsed` pour convertir un nombre d’images et un taux en secondes |

Les paquets s’installent depuis un dossier local. Cet exemple crée une
bibliothèque, la fixe dans un projet puis l’emploie avec `std:stats`.

```sh
t=target/release/trame
d=$(mktemp -d)
$t pkg init "$d/lib" outils 1.0.0
echo 'fn double(x: Num) -> Num { x * 2 }' > "$d/lib/lib.trame"
mkdir "$d/projet"
$t pkg add "$d/projet" "$d/lib"
$t pkg list "$d/projet"
$t pkg verify "$d/projet"
cat > "$d/projet/main.trame" <<'TRAME'
use "pkg:outils"
use "std:stats"
fn main() { print(double(median([3, 7, 5]))); }
TRAME
$t app run "$d/projet/main.trame"
```

Le programme affiche `10`. Versionner le verrou `trame.lock` avec
`trame-packages/`. Chaque bibliothèque y est copiée avec ses dépendances
résolues. Le chargeur contrôle l’empreinte à chaque import. Si le contenu
change, augmenter la version dans `trame-package.json` puis lancer
`$t pkg update "$d/projet" "$d/lib"`. La commande
`$t pkg remove "$d/projet" outils` retire l’entrée du verrou.
Le gestionnaire fonctionne hors ligne avec des versions exactes.

### Appeler un contrat depuis C et Rust

```sh
t=target/release/trame
d=$(mktemp -d)
echo 'use "std:units"' > "$d/time.trame"
$t export "$d/time.trame" "$d/api"
cat > "$d/demo.c" <<'C'
#include "api/trame.h"
#include <math.h>
int main(void) {
    return !(trame_elapsed(120, 60) == 2 && isnan(trame_elapsed(12, 0)));
}
C
gcc "$d/demo.c" -L"$d/api" -ltrame -o "$d/demo-c"
"$d/demo-c"
cat > "$d/demo.rs" <<'RS'
include!("api/trame.rs");
fn main() {
    assert_eq!(try_elapsed(120.0, 60.0), Some(2.0));
    assert_eq!(try_elapsed(12.0, 0.0), None);
}
RS
rustc --edition=2024 "$d/demo.rs" -L "$d/api" -o "$d/demo-rust"
"$d/demo-rust"
```

`export` exige un dossier de destination neuf. Les deux programmes lient
la même archive `libtrame.a` et se terminent silencieusement en cas de
succès. L’interface expose les fonctions numériques pures en double
précision. Le symbole C `trame_NOM` renvoie un NaN en cas de refus et
la fonction Rust `try_NOM` renvoie `None`.

## 2.0 Utiliser Cadence

[Cadence](../apps/cadence/main.trame) compare deux séries de mesures et
écrit un rapport Markdown. L’exemple fourni donne exactement 80 % de gain.
Avec le seuil 81, Cadence produit le rapport puis termine en échec.

```sh
t=target/release/trame
$t validate apps/cadence --native
$t app run apps/cadence/main.trame apps/cadence/sample.csv - 80
mkdir -p .trame
$t app build apps/cadence/main.trame .trame/cadence --static
.trame/cadence docs/editions-2.0.csv - 80
.trame/cadence docs/editions-osage-2.0.csv - 80
printf '%s\n' 'cas,avant_ms,apres_ms' 'audio,100,15' | .trame/cadence - - 80
```

La commande est `cadence [entrée.csv|-] [rapport.md|-] [gain_minimum]`.
Le tiret désigne l’entrée ou la sortie standard. Pour un rapport persistant,
donner un nouveau chemin de sortie. Le CSV simple contient une ligne
par essai, sans guillemets, avec un nom, une durée initiale strictement
positive et une durée finale positive ou nulle en millisecondes.
Le séparateur décimal est le point. En première ligne, l’en-tête
`cas,avant_ms,apres_ms` est facultatif.

Cadence additionne les médianes de chaque cas pour chaque stratégie,
puis calcule `100 × (1 − total_après / total_avant)`.
Les [18 paires du protocole initial](editions-2.0.csv) donnent 87,97 %
et les [18 paires aux niveaux d’optimisation d’Osage](editions-osage-2.0.csv)
donnent 88,13 %. Le seuil porte sur le résultat global avant arrondi.
Les [données de la seconde campagne](mesures-osage-2.0.jsonl) conservent
les durées en nanosecondes et les contrôles de sélection.

Le manifeste [trame.json](../apps/cadence/trame.json) déclare le point
d’entrée. Pour une application, `validate --native` contrôle les types et
la construction de l’exécutable, avec `executed: false`. Lancer ensuite
des cas d’usage explicites comme ci-dessus. Pour les contrats numériques,
`validate examples --native` compare aussi les appels purs observés aux
résultats des exécutables générés.

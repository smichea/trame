# Les contrats numériques de Trame 2.0

Cette page décrit les contrats scalaires. Les
[applications à blocs](guide-2.0.md#15-programmes-à-blocs) disposent d’une
syntaxe distincte pour les tableaux, les structures et les génériques.
Un même programme utilise une seule des deux syntaxes.

Le compilateur traduit les contrats en Rust ou produit des objets natifs
pour les fonctions pures grâce à Cranelift. L’export LLVM reste disponible
avec `emit`. Chaque déclaration tient sur une ligne. Le caractère `#`
ouvre un commentaire. Les références ne peuvent viser que des déclarations
antérieures. Le compilateur refuse les références
inconnues, les noms en double et les expressions qu'il ne peut pas justifier.

```text
type PixelTarget = finite(0)
type Retention = finite(1)
type PixelScale = extended(0)
const DEFAULT_TARGET: PixelTarget = 1
fn retained(target: PixelTarget, factor: Retention) -> PixelTarget = target / factor
accept PixelScale inf
reject PixelTarget inf
reject PixelTarget nan
```

## Valeurs et vérifications

Chaque type est nominal. Deux types de même domaine restent distincts.
Le domaine porte sur la valeur `f64` après arrondi, y compris les zéros
signés. La borne inférieure doit être finie et positive ou nulle.

| Notation | Domaine |
| --- | --- |
| `finite(m)` | Valeurs finies supérieures ou égales à `m` |
| `finite(m, M)` | Valeurs finies dans l’intervalle fermé de `m` à `M` |
| `extended(m)` | Même domaine avec l'infini positif |

`nan` et `-inf` sont exclus des deux. Une constante hors domaine ou un
exemple contradictoire empêche la génération. `accept` et `reject` génèrent
aussi des assertions Rust pour confronter la traduction au contrat.
Les entrées dynamiques passent par `Type::new(f64) -> Option<Type>`.
`get()` renvoie la valeur vérifiée. Le champ est privé au module généré.

## Calcul et contrats de fonction

```text
type Pixels = finite(0, 8192) unit pixel
type Factor = finite(1, 16)
type Ratio = finite(0, 16)
enum Axis(Horizontal, Vertical)
struct Sample(distance: Pixels, axis: Axis)
fn retained(distance: Pixels, factor: Factor) -> _ ensures result <= 8192 = distance / factor
fn guarded(distance: Pixels, factor: Ratio) -> Pixels requires factor >= 1 ensures result >= 0 = distance / factor
case retained(12, 4) = 3
case guarded(12, 0) = none
```

Les bornes de `finite(m, M)` sont inclusives, finies et ordonnées.
`unit pixel` étiquette les grandeurs. Une somme ou une différence exige
des unités compatibles. On peut déclarer une plage de sortie différente
dans la même unité. Pour un produit ou une division ordinaire, l’opérande
de droite doit être sans unité. La sortie conserve l’unité de gauche. En l’absence
d’unité, le résultat garde le type nominal de gauche et les deux opérandes
d’une addition ou d’une soustraction doivent avoir le même type.
Il n’y a aucune conversion d’unités implicite.

La division par un taux suit une règle supplémentaire. Si les unités
d’entrée sont `N` et `N_per_D`, le résultat peut être déclaré dans
l’unité `D`. Ni `N` ni `D` ne peuvent eux-mêmes contenir `_per_`.
Dans [la bibliothèque standard](../std/units.trame), `elapsed(120, 60)`
convertit 120 images à 60 images par seconde en 2 secondes. Le minimum
du taux exclut la division par zéro.

```text
use "std:units"
case elapsed(24000, 48000) = 0.5
reject FrameRate 0
```

Une fonction peut retourner un paramètre, une constante ou le résultat
d’un appel à une fonction antérieure. Les types des arguments doivent
correspondre exactement. Pour les expressions binaires `+`, `-`, `*`,
`/`, le compilateur calcule un intervalle à partir des valeurs extrêmes
des deux paramètres. Il exige des domaines finis, un diviseur strictement
positif et des résultats extrêmes finis dans le domaine cible. Les
opérations sur les entrées positives ou nulles sont monotones dans chaque
argument, en tenant compte du sens de variation. Pour `a - b`, le minimum
est ainsi obtenu avec le minimum de `a` et le maximum de `b`. Une preuve
qui dépend de corrélations entre paramètres peut être refusée.

Une clause `requires param >= n` ou `requires param <= n` restreint le
domaine avant la preuve. À l’exécution, une précondition non respectée
renvoie `none`. Une clause `ensures result >= n` ou `ensures result <= n`
doit être démontrée pour toutes les sorties présentes. Plusieurs clauses
peuvent se suivre. Placer toutes les préconditions avant les postconditions.
On peut aussi comparer deux paramètres de même type nominal ou borner le
résultat par un paramètre. Voir les [preuves de relations](guide.md#06-prouver-des-relations-entre-arguments).
Une fonction qui peut échouer renvoie `Option<T>` en Rust. Cette propriété
est transmise aux appels.

`-> _` infère le type de la valeur renvoyée, de la fonction appelée ou
de l’opérande gauche. Une lecture d’environnement directe exige un type
explicite. `struct` et `enum` génèrent des types Rust copiables, avec
champs publics et variantes sans charge utile. Les contrats de cette forme
portent sur des scalaires. La syntaxe pure exclut les références
mutables, les allocations explicites et la récursion. Les règles
d’emprunt des programmes hôtes restent celles de Rust.

## Cas de test et rejeu

```sh
t=target/release/trame
f=examples/geometry.trame
mkdir -p .trame
$t verify "$f" .trame/cas-v1.json
$t mutate "$f"
$t replay "$f" .trame/cas-v1.json
```

Les déclarations `accept` et `reject` sont vérifiées dès la compilation.
`case` vérifie les types des entrées et de la valeur attendue. La
comparaison effective du résultat a lieu dès la compilation, lors des
vérifications et dans les tests Rust générés. Les zéros signés restent distingués pour les résultats
de fonction. `verify` explore les bornes, leurs voisins représentables,
les valeurs non finies et les préconditions. Il fait varier un paramètre à
la fois et compte les deux issues des prédicats effectivement évalués,
avec court-circuit. Les lectures d’environnement sont signalées et
exclues du rejeu. Les observations sont écrites en JSON réutilisable.
Un fichier de rejeu sert à repérer un changement de comportement. Il
peut conserver un ancien défaut et doit être relu avant adoption.

`mutate` rend strictes les bornes inclusives, autorise l’infini quand
la finitude constitue son seul obstacle et substitue chacun des trois
autres opérateurs à un calcul binaire. Les mutations s’exécutent dans
l’interpréteur. Pour les opérations, il faut violer un contrat ou une
assertion écrite pour détecter le mutant. Une simple différence avec
une ancienne observation automatique ne suffit pas. Pour les domaines,
les sondes générées confrontent le prédicat modifié à la définition
déclarée. `example` indique si une assertion explicite le détecte.
Les survivants sont listés et ne font pas échouer la commande. Il
peut s’agir de mutations équivalentes. Ce score ne porte pas sur le
code Rust de l’utilisateur.


## Effet de lecture

```text
type Pixels = finite(0)
fn read_pixels() -> Pixels ! env = env(TRAME_PIXELS)
fn target() -> Pixels ! env = read_pixels()
```

La lecture impose l'effet `! env`, propagé aux appelants. Une fonction
qui omet cet effet ou le déclare inutilement est refusée. Le code Rust
généré renvoie `None` si la variable manque, si elle n'est pas numérique
ou si sa valeur sort du domaine. Le compilateur ne lit pas la variable.

La notation `! auto` infère l’effet et `! pure` impose la pureté.
L’absence d’annotation impose aussi la pureté. Pour exécuter une lecture,
utiliser par exemple la commande suivante.

```sh
TRAME_PIXELS=4 target/release/trame run examples/settings.trame target --allow-env
```

Les types et noms de variables d'environnement commencent par une
majuscule, les fonctions et paramètres par une minuscule. Les constantes
emploient des majuscules. Utiliser les lettres ASCII, les chiffres et
le soulignement. Les types des contrats numériques sont monomorphes. La récursion, les
expressions imbriquées et les effets arbitraires de bibliothèques Rust
sont hors du langage de contrats.

## Compilation

```sh
mkdir -p .trame
target/release/trame compile examples/settings.trame > .trame/settings.rs
rustc --edition 2024 --test .trame/settings.rs -o .trame/settings-test
.trame/settings-test
target/release/trame check examples/settings.trame .trame/settings.rs
```

Pour actualiser le module d'Osage depuis Trame, générer un fichier
temporaire puis le déplacer uniquement si la traduction réussit.

```sh
d=../osage/crates/osage-geometry
target/release/trame compile "$d/view.trame" > .trame/contracts.rs &&
  mv .trame/contracts.rs "$d/src/contracts.rs"
target/release/trame check "$d/view.trame" "$d/src/contracts.rs"
```

`check` peut aussi valider la source seule. Comparer les deux fichiers
détecte une traduction périmée. Osage conserve le Rust généré pour que
le compilateur Trame ne soit pas nécessaire à chaque compilation.

# Le langage Trame 0.1

Le compilateur traduit des contrats en Rust autonome. Chaque déclaration tient
sur une ligne. Le caractère `#` ouvre un commentaire. Les références ne peuvent
viser que des déclarations antérieures. Le compilateur refuse les références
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
| `extended(m)` | Même domaine avec l'infini positif |

`nan` et `-inf` sont exclus des deux. Une constante hors domaine ou un
exemple contradictoire empêche la génération. `accept` et `reject` génèrent
aussi des assertions Rust pour confronter la traduction au contrat.
Les entrées dynamiques passent par `Type::new(f64) -> Option<Type>`.
`get()` renvoie la valeur vérifiée. Le champ est privé au module généré.

Une fonction peut retourner un paramètre du type annoncé, appeler une
fonction antérieure avec des paramètres de types identiques, lire une
variable d'environnement ou diviser deux paramètres. La division accepte
un numérateur du type résultat `finite(0)` et un dénominateur de domaine
`finite(m)` avec `m >= 1`. Le résultat reste fini et compris entre zéro et
le numérateur. Les cas non démontrés sont refusés, même si certaines
valeurs particulières auraient été valides.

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

Les types et noms de variables d'environnement commencent par une
majuscule, les fonctions et paramètres par une minuscule. Les constantes
emploient des majuscules. Utiliser les lettres ASCII, les chiffres et
le soulignement. Les types ne sont pas génériques. La récursion, les
expressions imbriquées et les effets arbitraires de bibliothèques Rust
sont hors du langage.

## Compilation

```sh
mkdir -p .trame
target/debug/trame compile examples/settings.trame > .trame/settings.rs
rustc --edition 2024 --test .trame/settings.rs -o .trame/settings-test
.trame/settings-test
target/debug/trame check examples/settings.trame .trame/settings.rs
```

Pour actualiser le module d'Osage depuis Trame, générer un fichier
temporaire puis le déplacer uniquement si la traduction réussit.

```sh
d=../osage/crates/osage-geometry
target/debug/trame compile "$d/view.trame" > .trame/contracts.rs &&
  mv .trame/contracts.rs "$d/src/contracts.rs"
target/debug/trame check "$d/view.trame" "$d/src/contracts.rs"
```

`check` peut aussi valider la source seule. Comparer les deux fichiers
détecte une traduction périmée. Osage conserve le Rust généré pour que
le compilateur Trame ne soit pas nécessaire à chaque compilation.

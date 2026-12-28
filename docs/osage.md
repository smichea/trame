# Pilote Osage du 28 décembre 2026

Voir aussi [la campagne de validation de Trame 0.2](validation.md).

Le pilote initial porte sur le calcul des niveaux de détail. Une projection peut
être infinie lorsqu'un objet coupe le plan proche de la caméra. Une cible
d'erreur en pixels doit rester finie. Le contrôleur doit aussi accepter
une amélioration dont le prix correspond exactement au budget restant.

## Ce qui a changé

Le paquet Rust `osage-geometry` regroupe le planificateur et les indices.
Il n'a pas de dépendance externe. Le rendu existant passe toujours par
les réexportations de `osage-procedural`. Les valeurs publiques restent
des `f64`. Le code généré les valide à l'entrée et permet de calculer
une fois par vue le seuil de conservation des détails.

Le fichier `view.trame` se trouve dans le paquet Osage. Le fichier Rust
généré est livré avec lui. La compilation normale d'Osage est indépendante
de Trame. La commande `check` vérifie leur accord octet par octet.

## Méthode

Depuis Trame, sur une installation disposant déjà du cache Cargo et des
outils LLVM, exécuter les commandes suivantes.

```sh
cargo build --frozen
python3 scripts/check_osage.py ../osage --samples 9 --out .trame/complete
```

Le script compare le graphe enregistré et la sélection en direct. Pour
`crates/osage-geometry/src/detail.rs`, 10 paquets sont sélectionnés sur les
62 du workspace observé. Le script teste le cœur, sans lancer les dix suites
de consommateurs. Les tests de compatibilité du rendu ont été exécutés à part.

Une première mesure a montré que les 94 lignes exécutables du planificateur
étaient couvertes alors qu'une cible infinie pouvait être acceptée sans
échec dans les neuf tests d'origine. Une deuxième collecte a révélé quatre
lignes non atteintes dans les indices. Les nouveaux tests couvrent la valeur
infinie, les déclarations de topologie incohérentes et les productions de
sommets dont la taille diffère de la réservation.

Les 13 tests finaux atteignent 89/89 lignes du planificateur,
102/102 dans les indices et 34/34 dans les contrats, assertions générées
incluses. Les deux fichiers de tests séparés sont exclus de ce décompte.
Deux mutations dans une copie temporaire ont été détectées, l'une sur
la comparaison du budget et l'autre sur l'acceptation de l'infini.
Cela ne constitue aucune preuve d'absence de régression.

## Délai de retour

Chaque mesure lance un processus Python, inverse le sens d'écriture
d'une comparaison équivalente, recompile puis exécute les tests de la
bibliothèque. Elle utilise une copie du paquet isolée du reste du workspace.
La machine est partagée. Les deux séries finales ont été effectuées sous
des charges différentes avec un échauffement et neuf échantillons chacune.

| Série | Médiane | p95 |
| --- | ---: | ---: |
| 13 tests, première série | 700 ms | 915 ms |
| 13 tests, répétition | 532 ms | 764 ms |

Une série antérieure avec 11 tests sous forte charge a donné 1 060 ms
de médiane. Le p95 sur neuf essais correspond au maximum. La cible de
la seconde reste sensible à la charge. L'ancien essai direct de compilation
avec `rustc` et Bevy précompilé utilisait un protocole différent.

## Coût d'exécution

Le programme `plan_cost` calcule 4 096 vues de 128 placements. Les deux
versions comptent 17 195 936 triangles. On compare la validation manuelle
et le code produit par Trame au même niveau d'optimisation, avec le même
programme de mesure. Le premier contrôle par historique a signalé +29,74 %
pour la variante et +30,35 % pour la référence relancée. L'expérience
appariée alterne donc l'ordre des exécutables sur un processeur logique
fixe, avec 24 paires par processeur.

| CPU logique | Médiane manuelle | Médiane générée | Médiane des rapports généré / manuel |
| --- | ---: | ---: | ---: |
| 2 | 134,22 ms | 133,10 ms | 0,9954 |
| 6 | 187,89 ms | 186,96 ms | 0,9963 |

Les écarts sont inférieurs à 1 % sur les médianes appariées. Aucune
accélération générale du moteur ne peut être déduite de cet essai.
Les [durées brutes](mesures.json) sont en nanosecondes. Chaque paire
stocke la durée de référence puis celle du candidat, indépendamment de
l'ordre d'exécution. Environnement Linux x86-64, i5-1335U, Rust 1.99.0.

## Références de conception

Le suivi d'impact utilise les chemins déclarés par
[Cargo](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html).
La couverture suit le [format d'instrumentation Rust et LLVM](https://doc.rust-lang.org/rustc/instrument-coverage.html).
La distinction entre une ligne exécutée et une erreur détectée motive les
[tests par mutation](https://mutants.rs/). Le petit langage explore les
[types raffinés de F*](https://fstar-lang.org/tutorial/book/part1/part1_getting_off_the_ground.html)
et la propagation des [effets de Koka](https://koka-lang.github.io/koka/doc/book.html)
sur un domaine volontairement borné.

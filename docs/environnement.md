# Environnement de programmation

Les exemples utilisent `t=target/release/trame` et
`f=examples/geometry.trame`. `trame --help` liste les commandes et
`cargo install --locked --path .` installe l’exécutable dans le
répertoire Cargo de l’utilisateur. Le [guide pratique](guide-2.0.md)
présente les applications à blocs, l’éditeur intégré, les outils MCP,
la sélection des tests et l’utilisation de paquets.

## Compilation incrémentale

`build SOURCE ...` compile jusqu’à huit entrées numériques en parallèle,
dans la limite des processeurs disponibles. Chaque entrée inclut ses
imports. La sortie se trouve à côté de l’entrée, sous
`.trame/NOM_DU_FICHIER/module.rs`. Le cache local sous
`$XDG_CACHE_HOME/trame` ou `$HOME/.cache/trame` est privé à l’utilisateur
et peut être supprimé. Ne pas partager ce cache avec des tiers.
Un verrou par source sérialise les écritures. Les sorties sont remplacées
atomiquement fichier par fichier après les vérifications.

La clé d’une déclaration comprend ses jetons et les interfaces des noms
antérieurs référencés. Les paramètres, les types, les effets et les clauses
de contrat participent à l’interface d’une fonction. Son opération reste
dans le corps. Quand seul ce corps change, les appels gardent leur preuve
de typage et retrouvent la nouvelle définition par son nom. Les usages
sont approchés lexicalement, ce qui peut provoquer des vérifications
supplémentaires. Une révision du compilateur ou une somme de contrôle
invalide provoque un recalcul. `check` et `compile` relisent toujours
la source sans cache.

Les commandes `native` et `app build` partagent en outre des
[objets entre projets](guide-2.0.md#13-modules-et-objets-partagés).
Le cache distingue le code de chaque fonction ou spécialisation, la
cible et la révision du générateur. Le compilateur vérifie l’empreinte
de chaque objet avant réutilisation. La commande `modules SOURCE` affiche
le graphe de fichiers.

## Service résident

Pour les contrats numériques, lancer `trame serve` avec une requête JSON
par ligne sur l’entrée standard. Pour les tests de bibliothèques Rust,
utiliser [`test-server`](guide-2.0.md#12-sélection-des-tests-après-édition).
Chaque réponse rend le même `id`, la `generation` active, puis `result`
ou `error`. Exemple de conversation complète dans un shell.

```sh
target/release/trame serve <<'REQUESTS'
{"id":1,"op":"update","source":"type V = finite(0)\nfn same(x: V) -> _ = x","verify":true}
{"id":2,"op":"inspect","name":"V"}
{"id":3,"op":"run","name":"same","args":["4.5"]}
{"id":4,"op":"update","source":"type V = finite(-1)"}
{"id":5,"op":"run","name":"same","args":["4.5"]}
REQUESTS
```

La requête 4 échoue. La requête 5 utilise toujours la génération 1.
`update` reçoit le module entier. L’option `verify` ajoute les exemples et
les contrôles aux bornes avant activation. Les opérations `compile`,
`inspect` sans nom et `verify` renvoient le Rust, le module typé et le
bilan des tests. Les arguments de `run` sont des chaînes pour conserver
les valeurs spéciales. Le service reste local au processus et refuse la
lecture de variables d’environnement.

## Éditeur

`trame lsp` parle le [protocole LSP](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)
sur les flux standard. Il accepte la synchronisation intégrale, calcule
les positions en UTF-16 et publie le premier diagnostic de compilation.
Il propose les symboles globaux du fichier, le survol, les définitions
et la complétion sur un document valide. Les noms locaux et les références
entre fichiers restent hors du champ de la navigation. Pour un point
d’entrée enregistré, le serveur combine le texte en cours d’édition et
les fichiers importés présents sur disque. Un diagnostic de programme à
blocs peut être rattaché à la première ligne du document. La commande
`trame edit apps/cadence/main.trame` ouvre cet exemple dans Neovim.

Exemple pour Neovim avec `trame` dans le `PATH`.

```lua
vim.filetype.add({ extension = { trame = "trame" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "trame",
  callback = function()
    vim.lsp.start({ name = "trame", cmd = { "trame", "lsp" }, root_dir = vim.fn.getcwd() })
  end,
})
```

## Graphe interactif

`report SOURCE [HISTORIQUE.jsonl]` produit du HTML autonome sur la sortie
standard. La source peut être un contrat ou une application Trame, la
racine d’un workspace, un graphe Cargo sauvegardé, un index Rust ou un
instantané de `record`. Dans le cas d’imports, les lignes des déclarations
se rapportent au texte résolu.
Sélectionner un nom pour afficher ses dépendances directes, son impact
transitif et, si disponibles, ses tests observés. Le filtre accepte aussi
un chemin. L’historique de `bench` ajoute les médianes, le p95, la référence
et les alertes. Le rapport contient les noms et déclarations du projet.
Il exclut les arguments de commande du journal et ne charge aucune
ressource extérieure.

## Calcul numérique

La voie native de Trame utilise
[Cranelift et l’éditeur de liens du système](guide-2.0.md#16-exécutables-natifs).
La commande Clang ci-dessous sert uniquement à essayer l’export LLVM.
Les autres étapes fonctionnent sans elle.

```sh
t=target/release/trame
f=examples/geometry.trame
mkdir -p .trame
$t emit "$f" llvm > .trame/geometry.ll
clang -O2 -c .trame/geometry.ll -o .trame/geometry.o
$t emit "$f" wgsl retained > .trame/retained.wgsl
$t profile "$f" retained 262147
echo '[[12,4],[12,3]]' | $t batch "$f" retained auto
```

Le compilateur produit une représentation typée consultable par `inspect`.
L’interpréteur itératif et le générateur [LLVM](https://llvm.org/docs/LangRef.html)
utilisent les mêmes opérations. La sortie LLVM exporte les fonctions
pures sous le nom `trame_NOM`, en `double`. Elle retourne un NaN si
une entrée ou une précondition échoue. Tous les domaines Trame excluent
les NaN. Le Rust généré reste la voie qui expose les types nominaux,
les structures, les énumérations et les lectures d’environnement.

Les lots acceptent une fonction totale de deux paramètres, avec un unique
opérateur arithmétique dans l’ordre des arguments. `batch` lit un tableau
JSON de paires et conserve l’ordre. Les modes CPU classiques travaillent
en colonnes `f64`. Le mode `parallel` découpe les sorties en tranches disjointes.
Le mode `avx` exige x86-64 et la détection d’AVX à l’exécution.
`auto` mesure neuf répétitions après chauffe, alterne les variantes
et exige l’identité bit à bit avec la référence Rust avant de choisir la
meilleure médiane. Le profilage inclut les créations de threads et exclut
la lecture, la conversion des tableaux et le contrôle des résultats.
Utiliser directement le mode retenu pour les lots suivants afin
d’éviter une nouvelle calibration.

Avec `adaptive` ou `adaptive-f32`, la comparaison inclut également
le traitement direct des paires et la conversion par blocs de 512 paires,
sur un ou plusieurs fils. La préparation des tableaux et le contrôle
des résultats entrent alors dans les mesures. Le choix reste disponible
dans le cache. Un appel à `profile` le renouvelle.

### GPU facultatif

```sh
cargo build --locked --release --features gpu
target/release/trame profile examples/geometry.trame retained 262147 gpu
echo '[[12,4],[12,3]]' | target/release/trame batch examples/geometry.trame retained gpu
printf '%s\n' '[[12,4],[12,3]]' '[[8,2],[9,3]]' |
  target/release/trame stream examples/geometry.trame retained gpu
```

Le backend Vulkan via wgpu exécute le même [WGSL](https://www.w3.org/TR/WGSL/)
que `emit`. Le tampon d’entrée est un tableau de paires `vec2<f32>` au
groupe 0, liaison 0. Les résultats occupent la liaison 1. L’hôte doit
valider les domaines. Le [guide](guide-2.0.md#14-choix-cpu-et-gpu)
détaille les politiques adaptatives qui intègrent le GPU. Le mode historique `auto` se limite au CPU.

La voie GPU refuse les débordements, les valeurs sous-normales, les
conversions en zéro d’entrées non nulles et les sorties hors contrat. Chaque ligne est comparée à sa référence originale en
`f64`. Le seuil relatif est de huit fois `f32::EPSILON`, avec égalité
numérique exigée si la référence vaut zéro. Une soustraction avec forte
annulation peut ainsi échouer. En mode `gpu`, le temps rapporté couvre l’envoi, l’exécution
et la relecture. Il exclut la préparation du pipeline et la comparaison.
Le type d’adaptateur est indiqué pour distinguer un GPU du rendu logiciel.
Avec `stream`, les deux lots de même taille ci-dessus utilisent le même
pipeline et les mêmes tampons. Le second rapport indique
`"gpu_reused": true` et des valeurs recalculées sur les nouvelles paires.

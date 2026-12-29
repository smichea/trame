# Utiliser Trame 1.0

> Archive de la version 1.0. Pour les commandes actuelles, voir le
> [guide de Trame 2.0](guide-2.0.md). La version 2.0 intègre Cranelift,
> réutilise les ressources GPU et propose quatre outils MCP.

Trame s’adresse aux petites bibliothèques de calcul numérique et aux projets
Rust dont les tests prennent du temps. Le périmètre stabilisé est Linux
x86-64, la CLI, les fichiers de projet version 1 et les exemples du dépôt.
Les représentations internes du compilateur et les caches peuvent changer.

## Préparer le poste

```sh
cargo install --locked --path .
trame --version
trame doctor
trame init mon-projet
trame validate mon-projet
trame edit mon-projet/main.trame
```

Le cœur inclut l’interpréteur, la vérification des contrats et la génération
Rust et LLVM. `doctor` indique les outils trouvés dans le `PATH` et les
fonctionnalités de la construction. Le statut GPU indique si le backend
est compilé. Pour vérifier l’accès au matériel, lancer un profil GPU.

| Fonction | Dépendances facultatives |
| --- | --- |
| Objets et programmes natifs | Clang, éditeur de liens et bibliothèque C de la machine cible |
| Exécutable statique | En plus, archives statiques de la bibliothèque C |
| Couverture Rust | Cargo, rustc, `llvm-cov` et `llvm-profdata` compatibles |
| Mutations Rust | Cargo et la commande GNU `timeout` |
| Éditeur intégré | Neovim, testé avec la version 0.12.6 |
| Calcul GPU | Construction `--features gpu` et pilote Vulkan |
| Reproduction des campagnes | Python 3 et sources locales des paquets pilotes |

Les commandes de compilation et de test de projets Rust exécutent du code
local. Employer des sources de confiance. La copie temporaire d’audit
protège les fichiers originaux des mutations et ne constitue pas un
environnement isolé du système d’exploitation.

## 0.3 Validation Rust en continu

La référence est acquise sur une révision saine. L’exemple utilise la copie
locale d’Osage. Les chemins de l’instantané sont relatifs au workspace.

```sh
mkdir -p .trame
trame record ../osage osage-geometry .trame/geometry.json
trame test-server ../osage .trame/geometry.json
```

Écrire une requête JSON par ligne. Le champ `id` est renvoyé tel quel.

```json
{"id":1,"op":"qualify"}
{"id":2,"op":"smart"}
{"id":3,"op":"quick"}
{"id":4,"op":"full"}
{"id":5,"op":"reload"}
```

| Opération | Exécution |
| --- | --- |
| `quick` | Tests sélectionnés et derniers échecs encore actifs |
| `smart` | Toute la bibliothèque si la sélection est vide ou si son coût estimé atteint 75 % du total |
| `full` | Tous les tests unitaires actifs du même exécutable |
| `qualify` | Sélection puis suite complète via Cargo, avec comparaison des échecs |
| `reload` | Abandon de l’exécutable, réindexation et suite complète |

Le serveur garde une copie privée du binaire produit par Cargo, inspecte
la liste des tests, puis vérifie les empreintes des fichiers avant et après
chaque passage. Les résultats des tests sont recalculés. Une modification
des entrées suivies invalide le binaire. Les temps de `record` incluent le
processus instrumenté et servent d’estimation. La liste `priority` permet
de planifier les relances. Le harnais Rust reste maître de son ordre réel.

En automatisation, vérifier **`ok` dans chaque réponse**. Une requête en échec
laisse le processus vivant. Un fichier extérieur au graphe, un changement
d’outillage, de variables d’environnement ou d’options Cargo peut exiger
un redémarrage et un nouvel enregistrement. Les tests qui recherchent des
ressources à côté de leur binaire ou dépendent de chemins dynamiques
peuvent nécessiter `cargo test`. Garder la suite de référence en CI.

```sh
trame audit ../osage osage-geometry 10 > .trame/audit.json
```

L’audit recrée un paquet minimal dans un répertoire temporaire, exécute
ses tests de référence, puis ajoute des sondes aux décisions `if`
ordinaires et aux opérandes de `&&` et `||`. Le nombre final limite les
mutations des comparaisons. Avec zéro, seule l’instrumentation est faite.
Chaque test s’exécute dans son propre processus. `first_hits` donne
l’ordre de première observation des issues par test. L’indice `2*i`
représente faux au site `i` et `2*i+1` vrai. Cet ordre ne reconstitue pas
toutes les itérations d’une boucle.

Le périmètre comprend les petites bibliothèques sans dépendances, features
ni `build.rs`. Le code conditionnel, les macros, `if let`, les expressions
constantes et les dépendances implicites au manifeste limitent la fidélité
de l’audit. Un mutant qui ne compile pas ou dépasse 30 s est signalé à part.
Un survivant peut être équivalent ou révéler un test insuffisant.

## 0.4 Compilation incrémentale

```sh
trame build examples/budget.trame examples/geometry.trame
trame objects examples/budget.trame frame
trame objects examples/budget.trame frame
```

Le service résident partage les nœuds déjà vérifiés lorsque le texte,
l’ordre des déclarations et leurs dépendances le permettent. `objects`
construit uniquement les fonctions pures accessibles depuis le point
d’entrée demandé. Sans nom, toutes les fonctions pures sont traitées.
Chaque fonction possède un objet indexé par sa traduction LLVM, la
version de Clang et les options du générateur. Le compilateur vérifie
l’intégrité des objets avant réutilisation. Jusqu’à quatre compilations
indépendantes s’exécutent en parallèle. Le contrat exposé à l’appelant et
le code du corps sont suivis séparément. Un appel reste un appel de
symbole, de sorte qu’un changement interne peut se limiter à un objet et
à la liaison finale. Cela ne modifie pas les décisions internes de rustc.

## 0.5 Choisir une variante de calcul

```sh
cargo build --locked --release --features gpu
t=target/release/trame
$t profile examples/geometry.trame retained 262147 adaptive
$t profile examples/geometry.trame retained 262147 adaptive-f32
echo '[[12,4],[12,3]]' | $t batch examples/geometry.trame retained adaptive
```

`auto` conserve le comparatif historique des seuls noyaux CPU. Les modes
`adaptive` et `adaptive-f32` comparent les chemins complets disponibles,
avec cinq mesures après chauffe, dans un ordre tournant. Ils chronomètrent
la préparation des tableaux, les calculs, la validation et, pour Vulkan,
la création du pipeline et les transferts. Les variantes indisponibles ou
incorrectes apparaissent dans `excluded`. Le choix repose sur la médiane.

`adaptive` impose l’identité bit à bit avec la référence `f64`, y compris
le signe de zéro. `adaptive-f32` autorise le seuil numérique du
[backend GPU](environnement.md#gpu-facultatif). Chaque nouvel ensemble
de données est contrôlé, même en cas de réutilisation. En cas d’écart, le
mode adaptatif reprend le chemin scalaire. Le choix dépend du noyau, de
la taille exacte, de la politique de précision et des caractéristiques
matérielles détectables. `profile` force une nouvelle mesure. `batch`
réutilise le choix quand il existe. Relancer le profil en cas de changement
de charge, de pilote ou de répartition des entrées.

## 0.6 Prouver des relations entre arguments

```text
type Budget = finite(0, 1000000) unit triangle
fn remaining(limit: Budget, spent: Budget) -> Budget requires spent <= limit ensures result <= limit ensures result >= 0 = limit - spent
fn frame(limit: Budget, spent: Budget) -> _ = remaining(limit, spent)
case frame(12000, 4300) = 7700
case frame(100, 101) = none
```

Les comparaisons entre paramètres de même type nominal permettent de
prouver que la soustraction ne devient jamais négative. Trame propage
les bornes et les ordres transitifs, détecte les préconditions
contradictoires et vérifie les postconditions par intervalles et par
monotonie des opérations prises en charge. La première fonction refuse
un budget dépassé et l’appelante propage cette absence de résultat.
La preuve reste conservatrice. Les expressions dont l’innocuité ne peut
pas être établie sont refusées. `check`, `compile`, `build`, les objets
et le serveur LSP vérifient également les exemples explicites.

## 0.7 Créer un exécutable autonome

```sh
mkdir -p .trame
trame native examples/budget.trame frame .trame/frame --static
.trame/frame 12000 4300
.trame/frame 100 101
```

La commande produit un exécutable pour l’hôte. Trame génère les opérations
LLVM et un point d’entrée C pour les arguments et l’affichage. Clang
compile ces unités et assure la liaison. La construction demande Clang.
La cible statique s’exécute sans Trame, Rust, Clang ni bibliothèque
dynamique. Sans `--static`, la cible dépend de la bibliothèque C locale.

Les arguments sont numériques et positionnels. Le résultat normal est
écrit sur la sortie standard avec 17 chiffres significatifs au maximum.
Une précondition refusée donne `none`. Une valeur hors domaine ou une
arité incorrecte donne le code 2. Les fonctions avec effet `env` sont
exclues. Une nouvelle compilation n’écrase ni une sortie étrangère ni
un exécutable modifié manuellement. Les métadonnées de propriété sont
sous `.trame/native` à côté de l’exécutable.

## 0.8 Éditeur, débogueur, profilage et IA

```sh
trame edit examples/budget.trame
```

Cette commande lance Neovim avec `--clean`, les couleurs de syntaxe,
le serveur LSP et un panneau de résultats. L’éditeur utilise le fichier
enregistré pour le débogage et le profilage. Enregistrer avec `:w` puis
relancer le débogueur après une modification.

| Commande Neovim | Effet |
| --- | --- |
| `:TrameDebug frame 12000 4300` | Suspendre l’exécution à l’entrée |
| F9 sur la déclaration de `remaining` | Placer ou retirer un point d’arrêt |
| F5, F10, F11 | Continuer, avancer sans entrer, entrer dans l’appel |
| `:TrameRestart` | Revenir aux arguments initiaux |
| F6 | Vérifier les exemples et les bornes |
| `:TrameProfile frame 12000 4300` | Mesurer 1 000 passages |
| `:TrameContext remaining` | Voir les dépendances et l’impact |
| `:qa` | Quitter |

Depuis un terminal, `trame debug examples/budget.trame frame 12000 4300`
accepte les commandes `break remaining`, `continue`, `step`, `next`,
`status`, `restart`, `clear remaining` et `quit`. Sur un tube, chaque
commande produit une réponse JSON. `trame hotspots examples/budget.trame
frame 1000 12000 4300` mesure les étapes de l’interpréteur avec le
coût du débogage. Le profil regroupe les temps d’entrée et de retour
par fonction. Il ne mesure pas un exécutable natif optimisé.

Pour alimenter un outil local, `trame context SOURCE [NOM]` renvoie les
déclarations pertinentes, leurs lignes, les dépendances, les effets et
l’impact transitif. Pour les clients compatibles avec le [protocole MCP
2025-11-25](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle),
démarrer `trame mcp SOURCE` comme serveur [stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).
Exemple de configuration pour un client utilisant `mcpServers`.

```json
{
  "mcpServers": {
    "trame": {
      "command": "trame",
      "args": ["mcp", "/chemin/absolu/mon-projet/main.trame"]
    }
  }
}
```

Les trois [outils](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)
sont `trame_context`, `trame_verify` et `trame_run`. Le serveur lit une
copie en mémoire du module au démarrage. Le redémarrer pour charger une
nouvelle révision. Il refuse les chemins fournis par les requêtes,
les lectures d’environnement et l’exécution de code externe. Il n’appelle
aucun modèle. Le client qui lui demande le contexte reçoit du code source.
Choisir le client en fonction des règles de confidentialité du projet.

## 1.0 Validation quotidienne

`init` crée un module, un manifeste, un fichier de rejeu `golden.json`
et les exclusions Git. Exemple de manifeste `trame.json`.

```json
{
  "version": 1,
  "modules": [
    {"source":"main.trame","replay":"golden.json"},
    {"source":"budget.trame","rust":"generated/budget.rs"}
  ]
}
```

Seul le champ `source` est obligatoire par module. Les chemins doivent
rester dans le projet. Un manifeste inconnu, une source dupliquée ou un
champ inattendu sont refusés. `trame validate DOSSIER` exécute les
assertions et sondes, compare les observations enregistrées et vérifie
la conformité du Rust déclaré. `--native` reconstruit dans un dossier
temporaire les points d’entrée purs observés et vérifie chaque appel
sur l’exécutable. Les lectures d’environnement sont signalées et exclues.

```sh
trame validate examples --native
trame validate mon-projet
```

Après une évolution intentionnelle, produire un nouveau fichier de
rejeu avec `verify`, examiner les différences puis modifier le champ
`replay`. Garder un historique versionné des observations acceptées.
Une référence ne prouve pas l’absence de bugs.

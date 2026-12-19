# Agentix

Rust sélectionne le modèle, prépare le contexte, suit les tâches et enregistre les échanges avec leurs sources dans SQLite. La CLI et les adaptateurs TypeScript assurent les entrées et sorties, notamment les appels HTTP et leur annulation. Le mode par défaut fonctionne hors ligne avec un fournisseur simulé. Il affiche les souvenirs retrouvés sans lancer de modèle.

## Interface Windows

Depuis la racine du projet, `npm run ui` compile et ouvre **Assistant local**. Après compilation, tu peux aussi ouvrir directement `target\debug\assistant-desktop.exe`. Garder le projet à son emplacement de compilation, avec Node dans le PATH et le runtime WebView2 de Windows disponible. Fermer la fenêtre avant de recompiler.

- **Discussion** démarre en simulation. Choisis ton modèle dans la saisie, juste à droite de l’image. Entrée envoie le message, Maj + Entrée ajoute une ligne. Les compteurs sous la saisie affichent le débit et l’occupation de la fenêtre de contexte du dernier appel. Échap interrompt la tâche.
- **Réflexion** apparaît à côté du modèle texte local. Choisis **Instantané** pour une réponse directe, **Médium** pour le quotidien, **High** pour une analyse plus poussée ou **Ultra** pour un problème difficile. Le choix reste actif dans la fenêtre jusqu’au prochain changement. Il s’applique aussi à **Reprendre** dans l’Atelier. Une nouvelle fenêtre démarre sur Médium.
- **Images** fonctionne avec NemoChonk et Qwen Q3 ou Q4 en discussion et en Atelier. Clique sur l’icône image ou colle une capture avec Ctrl+V. Le message accepte une image PNG, JPEG ou WebP de 20 Mio maximum. Vérifie la miniature puis envoie avec ou sans question. Le premier envoi peut recharger le modèle. L’image est liée au tour courant. Pour une nouvelle analyse, joins-la de nouveau. Voir [la vision locale](docs/adr/016-vision.md).
- **Réponses Markdown** affiche les titres, le gras, l’italique, le texte barré, les listes, les tableaux, les citations et le code pendant la génération et dans l’historique. Utilise **Copier** sur un bloc de code ou une citation. Les adresses des liens restent du texte et les images distantes ne sont pas chargées.
- **Micro** à gauche du bouton d’envoi ouvre Haru 4B FP16. Clique sur **Démarrer la conversation** pour ouvrir le micro ou **Écouter sans micro** pour un aperçu. **Discussion** ramène au chat avec le modèle texte précédemment choisi.
- **Paramètres** en bas du volet gauche ouvre **Mémoire** pour ajouter, réviser ou oublier les notes de la discussion active. Le volet affiche les 50 dernières discussions. Son bouton de repli reste accessible en mode réduit.
- **Gérer les modèles** dans le sélecteur affiche les profils présents et permet de libérer un modèle chargé. **VRAM** affiche les jauges des cartes utilisées ou de la première carte au repos.

L’application utilise le chemin `database` de `config/defaults.json`. Chaque nouvelle discussion possède un identifiant distinct. Les sessions de la CLI restent séparées. Voir [les choix du bureau Rust](docs/adr/007-bureau.md).

## Modifier l’application avec le modèle choisi

1. Choisis un modèle texte local puis active **Atelier** en haut à droite. En simulation, le bouton ouvre le sélecteur. Aucun modèle n’est imposé. Le premier message charge le modèle choisi.
2. Décris la modification. Par exemple, « Ajoute un bouton pour copier une réponse complète et teste son comportement ». Le modèle utilise les outils de l’Atelier pour lire les sources et modifier un brouillon. Une autre demande en mode Atelier reprend ce brouillon. Désactive **Atelier** pour discuter normalement.
3. Le volet **Activité** garde les outils, leurs résultats et le raisonnement transmis par le modèle dans la base locale de la discussion. Après redémarrage, ouvre la discussion dans la liste des récentes et sélectionne une étape pour la revoir. Cette [chronologie](docs/adr/019-activite-atelier.md) peut contenir du code privé. **Code** ouvre les changements du brouillon. Poursuis en Atelier pour affiner la copie ou utilise **Abandonner**. L’atelier sauvegarde le brouillon après chaque outil. Après une interruption, clique sur **Reprendre** ou précise ta demande. La [reprise locale](docs/adr/015-reprise.md) conserve les modifications et un journal récent dans `data/atelier/brouillon.json`.
4. **Appliquer** vérifie TypeScript, remplace la version principale dans la fenêtre courante et recharge l’interface avec tes droits Windows et tes données. Les exécutables Rust sont réutilisés. Tu peux aussi ouvrir **Code → Tester la copie** pour exécuter la suite complète.
5. Pour Rust et les manifestes de construction, **Tester la copie** compile et exécute la suite complète dans le dossier temporaire `data/atelier/essai`. En cas d’échec, demande au modèle de lire le rapport et de corriger les erreurs. Après réussite, **Appliquer à la version principale** fusionne les sources et les sorties compilées dans la racine, puis ferme l’essai. Pour ces changements, ferme la fenêtre : l’exécutable est alors remplacé, le dossier d’essai supprimé et l’application relancée automatiquement. L’essai dans une fenêtre séparée reste facultatif via **Code** ; il utilise une base séparée et doit être fermé avant d’appliquer. Un abandon, un échec ou une application supprime `data/atelier/essai`.

Si l’Atelier répète son analyse ou accumule les lectures sans avancer, il peut interrompre la réflexion et demander un bilan sans outil. Le volet **Activité** indique les tentatives écartées. Le bilan précise les fichiers modifiés et l’état des tests. Consulte [les règles de supervision](docs/adr/025-supervision-atelier.md) pour les seuils et les limites.

La version principale est l’unique version conservée : il n’y a plus de bouton **Version**, de retour à l’original ni de copies `data/atelier/<uuid>`. [Fonctionnement et limites de l’atelier](docs/adr/013-atelier.md).

## Démarrage sous Windows

Prérequis testés sur Windows x64 avec Node.js 22.16, npm 10, Rust stable 1.100.1 et les outils de compilation C/C++ MSVC. Cargo compile SQLite avec FTS5 via `rusqlite`. Seuls les tests de compatibilité des anciennes bases utilisent `node:sqlite`, qui peut émettre un avertissement expérimental sous Node 22.16.

Depuis la racine du projet, après extraction d’une copie neuve, exécuter les commandes suivantes. La première installation utilise npm et Cargo pour les dépendances de compilation. Aucun poids de modèle ne fait partie de l’installation.

```powershell
npm ci --ignore-scripts
npm run demo
npm test
```

La commande `npm run demo` compile les deux langages, ouvre la session `demo`, y inscrit une note sur Atlas, puis pose une question. Les événements apparaissent sur la sortie d’erreur et le résultat sur la sortie standard. La ligne finale doit contenir `[Simulation]` et `Le projet Atlas utilise Rust et TypeScript.` La compilation reste disponible pour les commandes suivantes.

```powershell
npm start -- hardware
npm start -- hardware 8192
npm start -- models
npm start -- remember gpu "RTX 4070 SUPER"
npm start -- ask "Quel est mon GPU ?"
npm start -- memory
npm start -- events
npm start -- live
```

Dans `live`, chaque ligne soumet une tâche sans attendre la précédente. `/tasks` liste les tâches en cours. `/cancel` suivi du début non ambigu d’un identifiant annule une seule tâche. `/quit` arrête les tâches en cours et ferme les composants. La fin d’un flux redirigé attend leur conclusion. `/code` demande explicitement une analyse au moteur de programmation configuré.

`hardware 8192` cherche une carte capable de recevoir **8 192 Mio au total** pour les poids, KV, activations, buffers et espaces de travail. La marge de sécurité est déduite séparément de la VRAM libre de chaque carte. La plus petite capacité disponible suffisante est privilégiée. Une recommandation nulle indique qu’aucune carte ne convient ou qu’aucun besoin n’a été précisé. Cette mesure ponctuelle ne réserve aucune mémoire.

## Discuter avec un modèle GGUF installé

Sur cette machine, `npm run local` ouvre une conversation avec le profil `llama`. Le serveur reste chargé jusqu’à `/quit`. Les échanges utilisent la session `local` par défaut, commune aux profils. La simulation et la démonstration conservent leurs sessions séparées.

| Commande PowerShell | Effet |
| --- | --- |
| `npm run local` | Lancer le modèle du profil par défaut et discuter |
| `npm run local -- ask "Explique-moi les éclipses"` | Poser une seule question puis arrêter le serveur |
| `npm.cmd run local -- --profile deepseek live` | Choisir le deuxième profil de cette machine |
| `npm.cmd run local -- --profile nemochonk live` | Discuter avec NemoChonk Nano 95B A7B Heretic IQ3_XXS |
| `npm.cmd run local -- --profile nemochonk --thinking instant ask "Combien font 17 × 24 ?"` | Choisir le mode de réflexion avant `ask` ou `live` avec `instant`, `medium`, `high` ou `ultra` |
| `npm.cmd run local -- --profile nemochonk check` | Tester le rappel en mémoire temporaire et afficher la VRAM libre avant et après chargement sur chaque carte |
| `npm.cmd run local -- --profile qwen4 live` | Discuter avec Qwen 4 35B A3B Abliterated Q4_K_M |
| `npm.cmd run local -- --profile qwen4 check` | Tester Qwen avec une note fictive en mémoire, puis libérer la carte |
| `npm.cmd run local -- --profile qwen4q3 live` | Discuter avec Qwen 4 UD-Q3_K_XL, contexte de 131 072 tokens |
| `npm.cmd run local -- --profile qwen4q3 check` | Vérifier le chargement, le placement, la calibration et le rappel sur une note fictive |
| `npm.cmd run local -- --profile qwen4q3 tune` | Comparer MTP 0 à 4 hors ligne et conserver les mesures pour ce placement |
| `npm run local -- check` | Vérifier le chargement, le rappel d’une note fictive et les mesures dans une base en mémoire |
| `npm run local -- remember projet "La ville choisie est Strasbourg"` | Confirmer une note dans la session locale, sans charger le modèle |
| `npm run local -- memory` et `npm run local -- events` | Relire les souvenirs ou les mesures sans charger le modèle |

Sous PowerShell, préférer `npm.cmd` si la commande transmet une option telle que `--profile` ou `--confirm`. La réponse apparaît au fil de la génération. Seul un échange terminé et dont les sources restent valides est écrit en mémoire. Pour annuler, saisir `/cancel` suivi du début de l’identifiant affiché. Les réponses concurrentes supplémentaires s’affichent en bloc.

### Créer un profil sur une nouvelle machine

Compiler avec `npm run build`. Copier [le profil exemple](config/llama.example.json) vers `config/llama.local.json` et y renseigner les chemins absolus de confiance de `llama-server` avec CUDA et du fichier GGUF. Les fichiers `config/<nom>.local.json` sont exclus de Git. Ils ne contiennent ni poids de modèle ni clé d’API. Un changement d’emplacement du serveur ou du modèle nécessite d’actualiser le profil.

Le profil fixe l’identifiant, la fenêtre, la limite de sortie et le budget estimé `requiredMib`. Pour les modèles 9B, Rust cherche la carte dont la VRAM disponible suffit, avec la plus petite marge restante. Le lancement est refusé si aucune carte ne convient. Pour imposer une carte, consulter `npm start -- hardware` puis définir par exemple `$env:ASSISTANT_GPU = '0'`. Pour revenir au choix automatique, exécuter `Remove-Item Env:\ASSISTANT_GPU`. Le serveur utilise une seule carte.

### NemoChonk Nano 95B A7B

Le [profil NemoChonk](config/nemochonk.example.json) utilise la quantification Heretic IQ3_XXS et son projecteur BF16. Sur une nouvelle installation, copie l’exemple dans `config/nemochonk.local.json` et adapte les chemins. Le champ facultatif `cudaRuntimeDir` indique le dossier local de confiance des bibliothèques CUDA si elles manquent près du serveur.

Le premier message charge le modèle avec une fenêtre de 98 304 tokens, dont 4 096 pour la génération. Le premier envoi d’image charge aussi le projecteur. Ce profil demande deux GPU disponibles, sans `ASSISTANT_GPU`. Si la mémoire libre de la première carte est un peu juste, il conserve automatiquement les experts d’un ou deux blocs supplémentaires en RAM. Le MTP reste désactivé après les [mesures de débit](docs/adr/017-nemochonk.md).

La réflexion, la réponse et les arguments d’outils partagent ces 4 096 tokens. Les [modes de réflexion](docs/adr/024-reflexion.md) limitent la réflexion à 0, 256, 1 024 ou 2 048 tokens par génération. Changer de mode conserve le modèle en mémoire. Instantané garde le coût du chargement initial et de la lecture du contexte. Si une réponse ou un appel dépasse encore la limite de sortie, demande une réponse plus courte ou des modifications par petites étapes.

### Qwen 4 35B A3B

Le [profil Qwen](config/qwen4.example.json) utilise le fichier local `Qwen4-35B-A3B-Abliterated-Q4_K_M.gguf`. Sur une autre installation, copier ce profil dans `config/qwen4.local.json` et adapter les deux chemins. Le premier message charge le modèle avec un contexte de 65 536 tokens et une limite de sortie de 16 384 tokens.

Le [profil Q3](config/qwen4q3.example.json) utilise les deux fragments UD-Q3_K_XL. Copier son exemple dans `config/qwen4q3.local.json` sur une nouvelle installation. Désigner le premier fragment, conserver le second dans le même dossier. Le bureau propose les deux quantifications séparément. La simulation reste le choix initial.

Rust lit les en-têtes GGUF et place autant de couches d’experts que possible sur une seule carte. La table n-gram reste en RAM. La marge par défaut est de 1 024 Mio. La commande facultative `tune` charge cinq fois le modèle et utilise deux textes synthétiques. Le bureau et la CLI réutilisent les mesures au prochain chargement compatible. Sans calibration, MTP vaut 2. Voir [la méthode et les résultats sur RTX 3090](docs/adr/012-placement-gguf.md).

## Haru FP16

Le profil [config/haru.example.json](config/haru.example.json) décrit les paramètres du fichier local `config/haru.local.json`. Le champ `file` désigne le fichier GGUF FP16. L’adaptateur vérifie le type de poids avec `speech info`. Le profil actuel ne charge ni Q8 ni référence vocale Paul. Aucun modèle n’est téléchargé automatiquement.

Sur cette machine, le profil local active le direct et l’aperçu avec `"liveEnabled": true` et `Vulkan0` (RTX 3090). L’exemple garde le direct désactivé. Vérifie le périphérique avec `speech devices` sur une autre machine. Les indices Vulkan et CUDA peuvent différer. Voir [les commandes de discussion](docs/adr/018-commandes-discussion.md).

Deux commandes restent disponibles pour un essai volontaire sur fichier, sans micro ni lecture sonore, après `npm run build`.

| Commande | Fonctionnement |
| --- | --- |
| `npm run voice -- check` | Windows fabrique une question synthétique fixe en français. Haru génère le WAV de réponse. |
| `npm run voice -- file "ma question.wav"` | FFmpeg ajoute des pauses à une copie du WAV pour laisser Haru répondre. |

Les fichiers produits restent dans un dossier distinct sous `data/voice/`. Les échanges de Haru sont isolés de la mémoire et des outils. Les commandes `local voice` sont désactivées. Aucune réponse des modèles texte n’est lue par Windows. Voir [la décision sur le mode vocal et le Markdown](docs/adr/009-bureau-markdown.md).

## Sessions et mémoire

La session par défaut s’appelle `simulation` ou `local` selon le fournisseur conversationnel. La démo force toujours sa propre session et désactive les intégrations. Pour la relire dans PowerShell, utiliser `$env:ASSISTANT_SESSION = 'demo'`, puis `npm start -- memory`. Pour isoler deux projets, utiliser deux noms de sessions distincts. Aucune recherche ne traverse les sessions.

- `remember` accepte une clé et le texte d’une note explicitement confirmée. Réutiliser la clé pour corriger cette note. Une valeur identique conserve le même identifiant.
- `memory` affiche les 50 derniers souvenirs valides. Une correction conserve l’original historique et invalide ses réponses dérivées.
- `forget` exige l’identifiant exact donné par `memory` et l’option `--confirm`. La suppression inclut les réponses dérivées de cette version. Les autres versions, les questions indépendantes et les métadonnées des événements restent conservées. Il ne s’agit pas d’un effacement physique des secteurs, journaux ou sauvegardes.
- `events` retourne au maximum 200 événements de la session. Durée de tâche, nombre de souvenirs, estimation du contexte et compteurs de tokens fournis par le serveur sont disponibles.

La base par défaut est `data/memory/assistant.sqlite`, sous la racine du projet. Rust ouvre les bases v2 existantes directement. À la première ouverture d’une base v1, il reconstruit l’index de recherche et passe à la version 2 dans une transaction. Une version inconnue est refusée. La base contient les conversations en clair. Éviter les secrets. Le dossier de données et les variables locales sont exclus de Git.

## Brancher un serveur conversationnel déjà lancé

Démarrer séparément un serveur compatible Chat Completions, par exemple llama-server avec un modèle déjà installé. Déclarer son identifiant réel et ses limites. L’adresse est une origine seule, sans chemin. L’adaptateur ajoute `/v1/chat/completions`.

```powershell
$env:ASSISTANT_MODEL = 'identifiant-du-modele-local'
$env:ASSISTANT_URL = 'http://127.0.0.1:8080'
$env:ASSISTANT_CONTEXT = '4096'
$env:ASSISTANT_OUTPUT = '512'
npm start -- ask "Présente-toi en une phrase."
```

`ASSISTANT_TOKEN` est facultatif. En cas d’erreur du serveur configuré, la tâche échoue explicitement. Les redirections sont refusées. Seuls 127.0.0.1, localhost ramené à IPv4 et [::1] sont acceptés. Cette configuration utilise les commandes ordinaires de la CLI. La commande explicite `local` utilise le serveur et les limites de son profil.

## Brancher OpenCode V1

L’adaptateur est destiné à un serveur **V1** qui expose les routes `POST /session`, `POST /session/{id}/message` et `POST /session/{id}/abort`. Une version exposant uniquement les nouvelles routes `/api/session` est incompatible.

Démarrer le serveur de confiance dans le dépôt à analyser, avec un fournisseur réellement local et des permissions restrictives. Vérifier également l’absence de relais cloud, de partage automatique, de plugins ou de modèles auxiliaires distants. La restriction des connexions de la CLI ne régit pas les connexions sortantes d’un processus tiers. Ne pas utiliser un dépôt contenant des secrets sans l’isoler.

```powershell
$env:ASSISTANT_CODE_URL = 'http://127.0.0.1:4096'
$env:ASSISTANT_CODE_PROVIDER = 'identifiant-du-fournisseur-local'
$env:ASSISTANT_CODE_MODEL = 'identifiant-du-modele-de-code'
npm start -- code "Repère les points d’entrée de ce projet."
```

Le nom du fournisseur et celui du modèle doivent correspondre à la configuration OpenCode. Si le serveur exige une authentification, la CLI utilise `OPENCODE_SERVER_PASSWORD` et éventuellement `OPENCODE_SERVER_USERNAME`. Chaque tâche crée une nouvelle session. Le serveur doit renvoyer les règles de lecture demandées avant de recevoir le prompt. L’application ne valide aucune permission en attente. Un arrêt non confirmé est signalé dans les événements. Seuls les contrôles du système d’exploitation peuvent isoler réellement un serveur tiers.

## Configuration et vérification

Les valeurs communes résident dans [config/defaults.json](config/defaults.json). Les variables d’environnement ont priorité. Les autres réglages disponibles sont `ASSISTANT_DB` (chemin absolu, relatif à la racine ou `:memory:`), `ASSISTANT_PERSONA` et `ASSISTANT_GPU_MARGIN_MIB`. Aucun fichier .env n’est lu automatiquement. Les capacités des modèles sont déclaratives. Une liste vide ou une valeur nulle signale des informations non renseignées.

| Commande | Contrôle |
| --- | --- |
| `npm run build` | Compilation Cargo et TypeScript |
| `npm run check` | Frontières des modules et typage strict |
| `npm test` | Tests Rust, construction du binaire, contrôles et tests Node |
| `cargo test --locked` | Moteur et mémoire SQLite sans Node |
| `cargo fmt --all -- --check` | Formatage Rust |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Analyse statique Rust |
| `npm start -- help` | Commandes de la CLI compilée |

La suite standard exécute le vrai moteur Rust et SQLite, avec requêtes et réponses HTTP simulées en mémoire. Pour utiliser des serveurs HTTP de test temporaires sur la boucle locale, lancer la suite avec `$env:ASSISTANT_TEST_TCP = '1'`. Cette variante ne requiert aucun modèle.

## Organisation

| Dossier | Responsabilité |
| --- | --- |
| `crates/engine/src` | Registre, transitions des tâches, événements, rappel, préparation des messages, épisodes, calcul GPU |
| `crates/memory/src` | Pilote SQLite, migrations, sessions, recherche FTS5, révisions et liens de provenance |
| `crates/native/src` | Composition Rust, protocole local sur flux standard, sondes CPU, RAM et NVIDIA |
| `crates/desktop/src` | Fenêtre Rust, navigation, sessions, cycle de vie des processus, génération du visuel |
| `apps/view` | Présentation HTML et CSS, interactions TypeScript strict sans accès Node |
| `apps/cli/src` | Composition et commandes |
| `packages/core` | Contrats, événements typés, cycle de vie |
| `packages/native` | Client asynchrone du binaire Rust |
| `packages/orchestrator` | Appels asynchrones aux agents, signaux d’annulation et publication des événements confirmés |
| `packages/agents` | Agents conversation et programmation |
| `packages/transport` | Contrôle des origines et transport HTTP local |
| `packages/inference`, `packages/integrations` | Simulation, Chat Completions et OpenCode V1 |
| `scripts`, `tests`, `crates/*/tests` | Règles d’architecture, tests unitaires, intégration et CLI |
| `docs/adr` | Décisions et limites documentées |

Voir [la migration du journal et des tâches](docs/adr/004-memoire-native.md), [le bilan initial](docs/phase-1.md) et [les mesures avec les deux modèles locaux](docs/adr/005-llama-local.md).

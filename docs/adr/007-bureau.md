# ADR 007 — Interface Windows pilotée en Rust

Décision du 16 décembre 2026.

Les choix actuels de rendu et de profils vocaux sont décrits dans l’[ADR 009](009-bureau-markdown.md).

## Architecture

Le binaire `assistant-desktop` utilise [Tao](https://docs.rs/tao/0.38.0/tao/) pour la fenêtre et [Wry](https://docs.rs/wry/0.58.2/wry/struct.WebViewBuilder.html) pour afficher le document dans WebView2. Rust crée le visuel en SVG au lancement et sert un seul document par un protocole interne. L’interface ne démarre aucun serveur HTTP. Le runtime de llama.cpp conserve sa connexion sur la boucle locale pendant l’usage d’un modèle texte.

La vue TypeScript stricte gère le DOM et la saisie. Elle n’importe ni Node ni les adaptateurs. Les messages, transcriptions, erreurs, titres et notes sont insérés comme texte. Les navigations externes et les nouvelles fenêtres sont refusées. Rust décode une liste fermée de commandes et décide des transitions, de la sélection des profils et de l’accès aux notes. Le moteur métier est indépendant de la fenêtre.

## Icône de l’application

La barre latérale et les réponses utilisent le symbole vectoriel `#logo` de `apps/view/index.html`. Les tailles de 16 à 48 pixels de `crates/desktop/assistant.ico` reprennent ce dessin contrasté. Les tailles de 64 à 256 pixels proviennent du visuel haute définition `apps/view/assistant.png`.

Le script de construction Rust intègre le [groupe d’icônes Windows](https://learn.microsoft.com/fr-fr/windows/win32/menurc/icon-resource) à l’exécutable. Tao charge les tailles de la fenêtre et de la barre des tâches selon l’échelle de l’écran. L’atelier recopie l’ICO intégré dans chaque essai sans exposer de fichier binaire aux outils d’édition du modèle.

## Sessions et arrêt

Le bureau ouvre `assistant-memory` avec le même schéma SQLite que la CLI. Les sessions `desktop/<uuid>` disposent de leur propre historique. Les titres proviennent des messages utilisateur valides, ou du sujet d’une note. Une révision et un oubli sont reflétés au prochain affichage sans créer une seconde copie des données. Reprendre une discussion ne charge pas de modèle et n’active pas le micro.

Un thread Rust indépendant de la fenêtre gère les commandes. À la première requête, il lance par [processus enfant](https://doc.rust-lang.org/stable/std/process/struct.Command.html) le point d’entrée privé `apps/cli/dist/desktop.js`. Les échanges utilisent des lignes JSON sur les flux du processus. Le point d’entrée réemploie le runtime, les agents et les adaptateurs de la CLI. Il conserve le modèle texte pendant les tours successifs. Les variables de connexion de fournisseurs externes sont écartées. Les requêtes n’accordent aucune permission de code.

La fenêtre suit une seule tâche active. Une entrée vocale nécessite une action distincte dans le mode vocal. Haru ne persiste aucun échange. L’[essai de Haru sans micro](008-voix-haru.md) utilise des WAV temporaires internes. Avec un modèle texte, les tours vocaux terminés sont enregistrés avec leur provenance non vérifiée. Les commandes de programmation, le traitement de fichiers fournis par l’utilisateur et les générations simultanées restent disponibles dans la CLI.

Sur arrêt, changement de modèle ou fermeture de la fenêtre, Rust ferme l’entrée du processus. La [fin de lecture Node](https://nodejs.org/download/release/v22.16.0/docs/api/readline.html#event-close) déclenche l’annulation de la tâche et la fermeture du moteur et de ses processus. Un numéro identifie chaque processus afin d’écarter toute sortie tardive. Rust attend huit secondes avant un arrêt forcé du processus Node. Une interruption brutale au niveau du système peut empêcher le nettoyage des descendants.

## Vérification

La suite standard teste les transitions, la portée des sessions, les titres après révision et oubli, les commandes invalides et deux échanges simulés successifs sur le canal JSON. Les essais manuels sur Windows vérifient la présentation et la liste des modèles. Les deux profils texte sont également essayés sur le canal JSON avec une base en mémoire. Aucun modèle ou périphérique audio n’est requis par la suite standard.

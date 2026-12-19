# Bilan de la phase 1

Ce bilan décrit l’état du 14 décembre 2026. La [décision 005](adr/005-llama-local.md) décrit les essais ultérieurs sur la RTX 4070 SUPER, le lancement local et la diffusion des réponses.

La démonstration parcourt toute la chaîne locale. Elle démarre le moteur Rust, sélectionne l’agent conversationnel, rappelle une note SQLite, construit un contexte borné, exécute la simulation et écrit le résultat. Un autre processus peut ensuite relire la session et ses événements.

## Résultats au 14 décembre 2026

| Contrôle | Résultat observé |
| --- | --- |
| Moteur et mémoire Rust | 13 tests du moteur et 7 tests du journal SQLite réussis |
| Suite Node et TypeScript | 28 tests réussis, dont 4 tests CLI avec de vrais sous-processus et la compatibilité des bases produites par Node |
| Compilation et architecture | TypeScript strict et références de projets validés, compilation Cargo réussie |
| Matériel réel | Windows x64, Intel Core i5-14600KF, 32 600 Mio de RAM, RTX 4070 SUPER avec 12 282 Mio de VRAM |
| Recommandation GPU | Lors de l’essai, carte 0 proposée pour 4 096 Mio et aucune carte pour 32 768 Mio, avec une marge de 1 024 Mio |
| Mémoire | Versions temporelles, correction par clé, oubli récursif, retrait des sources en cours de génération, séparation des sessions et recherche accentuée validés |
| Concurrence | Conversation terminée pendant l’attente d’un agent de code simulé, puis demande d’annulation sur la route V1 |
| Serveurs HTTP | 8 scénarios testés en mémoire puis avec des serveurs temporaires sur 127.0.0.1, dont le trajet du contexte Rust vers Chat Completions, l’annulation avant envoi du prompt et l’appel à `/abort` en cours de génération |

Les 48 tests passent dans chaque mode, sans échec ni test ignoré. Rustfmt et Clippy passent également, avec les avertissements Clippy traités comme des erreurs. Le test TCP et les contrôles de formatage et d’analyse ont été exécutés hors du bac à sable qui en bloquait l’accès. Aucun modèle réel n’a été téléchargé ou lancé.

## Limites

Le mode texte ne diffuse pas les tokens. Les étapes locales et les durées sont journalisées, mais le délai du premier token et le débit de génération restent à instrumenter. Le budget de contexte est estimé. La capacité réelle du modèle et la longueur des prompts internes d’OpenCode ne sont pas interrogées.

Les accès SQLite se font dans le processus Rust. Un verrou d’écriture laisse la boucle Node disponible, mais peut retarder les commandes natives suivantes. L’historique est persistant, les tâches en vol ne reprennent pas après arrêt brutal. La gestion du GPU conseille une carte à partir d’une mesure instantanée. Elle ne pilote pas le placement, le chargement, le partage ni la quantification.

OpenCode V1 est limité à une nouvelle session d’analyse par demande. Aucune modification autonome de fichiers, exécution de terminal, publication, action système ou utilisation du navigateur n’est activée. La transcription, la synthèse, le duplex, la vision, la recherche vectorielle, le graphe et la consolidation ne sont pas intégrés.

## Prochaine étape

1. Valider un serveur Chat Completions avec un modèle déjà installé. Mesurer les tokens réels, la latence et la mémoire GPU.
2. Qualifier la version OpenCode disponible sur un dépôt de test, vérifier le refus d’écriture, l’absence de relais externe et l’interruption réelle. Conserver un adaptateur distinct si seule l’API récente est disponible.
3. Mesurer le délai des commandes natives en présence de plusieurs écritures concurrentes sur une base volumineuse.
4. Ajouter le streaming puis la cascade vocale interruptible. Mesurer la mémoire avant d’introduire les embeddings et le traitement multimodal.

## Décisions

- [001 — Frontière Rust et TypeScript](adr/001-moteur.md)
- [002 — Mémoire et évaluation](adr/002-memoire.md)
- [003 — Fournisseurs et permissions](adr/003-integrations.md)
- [004 — Journal et tâches en Rust](adr/004-memoire-native.md)

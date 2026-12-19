# 013 — Édition de l’application depuis le bureau

## Portée

Le mode Atelier donne à Qwen Q3 et Q4 accès à une copie du code de la version courante. Il couvre la vue, les agents, les adaptateurs, la CLI, les crates Rust, les schémas SQL, les tests, les scripts, les manifestes, la documentation et les exemples de configuration. Le mode normal conserve la génération progressive et la simulation reste le choix initial.

Les outils portent sur les fichiers texte admissibles du projet, avec un plafond de 256 Kio par fichier et 8 Mio pour les sources. Les fichiers cachés, liens, jonctions, modèles, dossiers de données, sorties de compilation, dépendances installées et configurations locales ne sont pas inclus. Les chemins sont relatifs et utilisent des barres obliques. Les secrets ne doivent jamais être placés dans les sources, les exemples ou les journaux de tests.

## Contrats et permissions

Le bureau reçoit une action explicite `develop`. L’adaptateur Qwen utilise les [appels de fonctions de llama.cpp](https://github.com/ggml-org/llama.cpp/blob/b13368/docs/function-calling.md) via le [serveur local](https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/README.md). Le processus Node transmet les demandes et les réponses sur son canal [JSONL](https://nodejs.org/download/release/v22.16.0/docs/api/readline.html). Il n’ouvre pas d’accès au terminal pour le modèle.

Rust possède la copie en mémoire. Les outils permettent de lister, chercher, lire, remplacer un passage unique, écrire ou supprimer un fichier et consulter le dernier rapport. Les permissions journalisées concernent cette copie. L’agent ne peut ni déclencher la compilation ni appliquer une version. Les instructions présentes dans des fichiers ou des souvenirs n’accordent aucun droit. La demande envoyée au modèle dans ce mode utilise le message courant sans le rappel de souvenirs. La discussion et la réponse finale restent dans l’historique.

Un tour réussi remplace le brouillon précédent. Un arrêt ou un échec abandonne le travail du tour sans perdre le brouillon précédent. Une modification change l’identifiant de révision et invalide les tests. La fermeture de la fenêtre perd le brouillon en mémoire. Le passage à une autre discussion exige de terminer ce brouillon ou de l’abandonner.

## Construction, essai et application

La racine principale contient l’unique version vivante. Après confirmation sur la révision affichée, le bureau vérifie que les sources de départ sont inchangées. Il prépare un seul dossier jetable, `data/atelier/essai`, libère le modèle puis lance [npm test](https://docs.npmjs.com/cli/v10/commands/npm-test/) sur un thread séparé avec npm et [Cargo](https://doc.rust-lang.org/cargo/commands/cargo-test.html) en mode hors ligne. Les dépendances Node installées dans le projet sont accessibles par la hiérarchie des dossiers. Aucun téléchargement automatique. La copie ne reçoit que les fichiers admissibles du brouillon ; les profils locaux et les données de la racine restent à leur place. Elle garde les exécutables, les sorties TypeScript et le journal de vérification. Les intermédiaires Rust sont nettoyés après la construction. La fermeture de la fenêtre ne garantit pas l’arrêt d’une compilation déjà autorisée.

**Tester et appliquer exécutent du code local avec les droits du compte.** Les scripts, les tests et le programme sont modifiables. Le mode hors ligne des gestionnaires de paquets ne confine pas le code exécuté. Il faut relire les changements avant de confirmer. Une réussite ne démontre ni l’innocuité du code ni la qualité de la fonctionnalité.

Pendant la vérification et l’essai facultatif, il existe au plus deux versions sur disque : la racine principale intacte et `data/atelier/essai`. L’essai ouvre l’exécutable de cette copie avec `--preview`, un verrou `essai.lock` et une base distincte `data/memory/preview.sqlite` dans le dossier candidat. Il faut fermer cette fenêtre avant de supprimer ou de remplacer le candidat.

Un abandon, un échec de vérification ou une application supprime `data/atelier/essai`. Il n’existe plus de pointeur `active`, de copie `data/atelier/<uuid>`, de sauvegarde `.previous` ni de commande `--original` pour revenir à une version antérieure.

Pour une modification TypeScript, CSS, HTML ou documentaire, **Appliquer** exécute `tsc -b` dans le candidat puis vérifie que la racine et le candidat correspondent toujours au brouillon testé. Le bureau applique atomiquement les écritures et suppressions du brouillon et les sorties compilées `dist` dans la racine principale, avec retour arrière en cas d’échec, puis supprime le candidat et recharge l’interface dans la fenêtre courante. Les exécutables Rust sont réutilisés.

Pour Rust, Cargo et les manifestes de construction, **Tester la copie** exécute la suite complète. Après réussite, **Appliquer à la version principale** effectue la même promotion atomique des sources et des sorties compilées, puis programme un assistant qui attend la fermeture de la fenêtre courante : il remplace les exécutables `assistant-desktop` et `assistant-native` de la racine, supprime `data/atelier/essai` et relance la version principale. L’exécutable en cours ne peut pas être écrasé sous Windows avant la fermeture. Les nouveaux brouillons repartent du code de la version principale acceptée.

## Vérification

La suite standard couvre le filtrage des chemins, la recherche, les modifications concurrentes, l’annulation du tour, les confirmations, l’invalidation, le candidat unique, la fusion atomique dans la racine, la suppression du candidat sur abandon ou échec, le verrou d’essai et le rechargement après application rapide. Deux tests explicites, exclus de la suite ordinaire, complètent ces vérifications après `npm run build`.

- `cargo test --locked --offline -p assistant-desktop qwen_edits_real_sources_in_memory -- --ignored` utilise le Q3 local, un historique en mémoire et une demande de remplacement CSS. Le changement reste en mémoire.
- `cargo test --locked --offline -p assistant-desktop build_independent_version -- --ignored` prépare le candidat avec une modification fictive de documentation, lance sa propre suite et vérifie que le binaire existe. Le dossier d’essai est supprimé ensuite.

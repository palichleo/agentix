# ADR 005 — Exécution locale de llama.cpp et réponses en continu

Décision du 16 décembre 2026.

## Choix

La commande explicite `local` démarre un serveur [llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) déjà installé. Elle lit le modèle GGUF sur place. La CLI ordinaire conserve la simulation hors ligne par défaut et la possibilité de joindre un serveur Chat Completions configuré séparément.

Les profils locaux utilisent le binaire CUDA b12977 de la machine, une fenêtre de 8 192 tokens, une sortie limitée à 1 024 tokens et un seul emplacement de génération. Le mode de raisonnement du modèle est désactivé pour ce premier usage conversationnel. Le serveur lit le GGUF en mode hors ligne, avec l’interface web, l’agent intégré et le chargement automatique de projecteurs désactivés.

## Chargement et arrêt

1. Rust lit la VRAM via [nvidia-smi](https://docs.nvidia.com/deploy/nvidia-smi/index.html). Il déduit la marge de 1 024 Mio sur chaque carte et vérifie le budget du profil. Un index imposé par `ASSISTANT_GPU` est respecté, même si cela conduit à refuser le chargement.
2. L’adaptateur Node limite le [processus enfant](https://nodejs.org/download/release/v22.16.0/docs/api/child_process.html) à la carte retenue en passant son UUID dans [CUDA_VISIBLE_DEVICES](https://docs.nvidia.com/cuda/cuda-programming-guide/05-appendices/environment-variables.html). La carte sélectionnée est donc CUDA0 pour ce processus. Aucune répartition des couches entre les cartes.
3. Le serveur choisit un port disponible sur `127.0.0.1`. Une clé éphémère est transmise dans son environnement. L’adaptateur lit le port annoncé par le processus, consulte `/health` et vérifie l’alias dans `/v1/models` avant de confier un message au serveur. Un échec arrête le lancement. Le format de la ligne d’écoute dépend de la version de llama.cpp.
4. La CLI garde ce processus pour toute la session interactive. Elle le ferme après une demande unique, une erreur de lancement ou la fin de la session. Les commandes de gestion de la mémoire, des événements et du registre s’exécutent sans charger de modèle. Une interruption brutale du processus parent peut empêcher le nettoyage.

## Réponse et mémoire

L’adaptateur lit les [événements SSE](https://html.spec.whatwg.org/multipage/server-sent-events.html) de Chat Completions. Il transmet à la CLI uniquement le contenu textuel du choix attendu. Le délai jusqu’au premier texte est mesuré depuis le début de la requête HTTP. La génération demande les [compteurs de tokens](https://github.com/openai/openai-node/blob/main/src/resources/chat/completions/completions.ts) et reprend le débit fourni par llama.cpp quand il est disponible.

Le texte affiché pendant la génération est provisoire. Seule une réponse non vide, terminée par `stop` puis `[DONE]`, peut être enregistrée. Un appel d’outil, une troncature ou une annulation interrompt le traitement. Rust vérifie encore les sources dans la transaction finale. Les mesures sont attachées à `TaskCompleted`. Le modèle ne peut ni confirmer sa réponse comme un fait, ni obtenir des permissions à travers la mémoire.

## Essais sur la RTX 4070 SUPER

Chaque profil a chargé un modèle 9B Q6_K sur la carte de 12 282 Mio. Le budget déclaré est de 8 400 Mio avant marge. La commande `local check` écrit un code aléatoire dans une base en mémoire, demande le code au modèle, vérifie le rappel de la note et le statut non vérifié de la réponse, puis ferme le serveur.

| Modèle | Chargement | Baisse de VRAM libre | Premier texte | Sortie |
| --- | ---: | ---: | ---: | ---: |
| MiMo V2.6 Distill Qwen 9B | 4,99 s | 7 230 Mio | 253 ms | 9 tokens |
| DeepSeek V4 Pro Qwen3.5 9B | 4,91 s | 6 828 Mio | 160 ms | 6 tokens |

Les deux rappels ont réussi. Ces observations ponctuelles sur des sorties courtes ne suffisent pas à classer les modèles. La variation de mémoire inclut les autres applications. Sur une question d’itinéraire utilisant une note fictive, MiMo a produit 167 tokens avec un premier texte à 323 ms et un débit rapporté de 59 tokens/s. Le texte enregistré correspondait à la réponse affichée. L’oubli de la note a supprimé la réponse dérivée.

En mode interactif, une première génération a été annulée après ses premiers caractères. Le même serveur a ensuite correctement répondu à une multiplication. Après `/quit`, le processus s’est fermé et la VRAM libre est revenue à environ 10 800 Mio.

La suite standard couvre le flux sans GPU ni modèle, notamment un découpage octet par octet, les erreurs, les annulations et la sélection de deux cartes simulées. La RTX 3090 et le fonctionnement avec deux cartes physiques restent à vérifier.

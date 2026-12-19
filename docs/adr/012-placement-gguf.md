# 012 — Placement des experts Qwen 4 et calibration locale

## Décision

Le profil `qwen4` conserve le Q4_K_M et son contexte de 65 536 tokens. Le profil `qwen4q3` ouvre le premier des deux fragments UD-Q3_K_XL avec une fenêtre de 131 072 tokens. Les deux utilisent le même calcul de placement dans la CLI et le bureau. La simulation reste le choix initial.

La [fiche Qwen](https://huggingface.co/Qwen/Qwen4-35B-A3B) décrit 40 couches, avec huit experts routés parmi 256 et un expert partagé. Le placement ne change pas le routage. La [table n-gram](https://huggingface.co/blog/qwen4) fournit seulement 16 lignes par token. Elle reste en RAM avec `per_layer_token_embd=CPU`.

## Calcul

Le lecteur Rust de l’adaptateur natif suit le [format GGUF v3](https://github.com/ggml-org/ggml/blob/master/docs/gguf.md) et les [tailles de blocs de llama.cpp](https://github.com/ggml-org/llama.cpp/blob/b13368/gguf-py/gguf/constants.py). Il vérifie les fragments, les tailles, les décalages et l’unicité des tenseurs. Il limite les en-têtes à 64 Mio par fragment et le nombre de fragments à 16. Il refuse les formats inconnus ou incomplets. Cette lecture cible les fichiers texte Qwen4 de cette installation.

Les trois matrices routées de chaque couche sont comptées séparément des poids fixes. La tête MTP reste dans le budget fixe, même si la spéculation est désactivée. Les couches du Q3 occupent 364 ou 416 Mio, celles du Q4 432 ou 498 Mio. Le lecteur a trouvé respectivement 10 987 et 13 429 Mio de table n-gram, arrondis au Mio supérieur.

Le moteur calcule la taille des poids résidents pour chaque préfixe de couches CPU autorisé par [llama.cpp](https://github.com/ggml-org/llama.cpp/blob/b13368/common/arg.cpp). Il ajoute une réserve de 3 328 Mio pour les caches, les graphes et le moteur, puis applique le minimum `requiredMib`. Au-delà de 131 072 tokens la réserve augmente d’un Mio par tranche de 64 tokens supplémentaires. Cette extrapolation reste à mesurer. La réduction initiale de la réserve à 2 304 Mio pour le Q4 a laissé moins de 1 024 Mio libres lors d’un essai. Les deux profils utilisent donc le même plancher.

Après déduction de la marge utilisateur, le moteur choisit le moins de couches CPU, puis la plus petite capacité disponible compatible, en respectant `ASSISTANT_GPU`. Il ne cumule pas les cartes. Une nouvelle mesure après chargement interrompt le serveur si la marge manque. Cette mesure ponctuelle ne garantit pas la mémoire disponible pendant une session entière.

## Essais sur RTX 3090

Mesures du 17 décembre 2026 avec i5-14600KF, 32 Gio de RAM, llama.cpp b13368 CUDA 13.5, Q3 et fenêtre de 131 072 tokens. Flash Attention, cache KV Q8, une séquence, lots de 4 096 et 2 048. Le serveur a signalé que `--cache-reuse` était incompatible avec ce contexte. Ce paramètre a été retiré du profil. La réutilisation ordinaire du préfixe de la séquence reste possible.

Chaque cellule agrège les durées de deux générations de 512 tokens, graine 42, température 1, top-p 0,95 et top-k 20. Le préfixe synthétique contient des fonctions Rust, suivi d’une question d’explication ou d’écriture de code. Le débit suit le compteur de décodage du serveur, hors chargement et traitement de l’entrée. Un tiret indique un essai non réalisé.

| Couches CPU | MTP | 4 096 tokens utilisés, tok/s | 65 536 tokens utilisés, tok/s |
|---:|---:|---:|---:|
| 12 | 2 | 70,79 | 68,43 |
| 4 | 2 | 105,59 | — |
| 0 | 0 | 112,28 | — |
| 0 | 1 | 133,32 | 121,90 |
| 0 | 2 | 133,55 | 124,07 |
| 0 | 3 | 123,83 | — |
| 0 | 4 | 110,24 | — |

Avec MTP 2, le gain de décodage atteint 89 % sur le contexte court et 81 % sur le contexte long. Il restait au moins 1 455 Mio libres aux relevés de fin de génération du Q3 intégralement sur GPU hors table n-gram. Les résultats dépendent du contenu et du taux d’acceptation. Le test ne mesure ni la qualité des réponses ni le temps total de travail d’un agent.

Les contrôles `check` ont retrouvé une note fictive et conservé la réponse comme non vérifiée. Le Q3 a laissé 2 195 Mio libres après chargement avec zéro couche CPU, le Q4 1 533 Mio avec trois couches CPU. La VRAM initialement libre était respectivement de 23 864 et 23 854 Mio. Le nombre de couches s’adapte à chaque démarrage.

## Calibration facultative

`npm.cmd run local -- --profile qwen4q3 tune` mesure les cinq réglages MTP sur deux entrées synthétiques de 4 096 tokens et 512 tokens de sortie chacune, via [le serveur local](https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/README.md). Ce test court emploie ses propres textes. Il ne consulte aucune conversation ni base mémoire. Le réglage 2 a gagné la calibration Q3 sur cette machine.

Le module natif compare les durées totales pour un même volume de sortie. La CLI écrit les dix durées dans `data/tuning` après succès complet, par renommage d’un fichier temporaire. La clé tient compte du chemin, de la taille et de la date des fragments, de l’exécutable et de sa date, de la fenêtre, de l’UUID GPU et du nombre de couches CPU. La clé ne vérifie pas le contenu complet des poids ou les versions des DLL. Après un changement de pilote ou de bibliothèque, relancer la calibration si nécessaire. Une mesure absente ou invalide laisse MTP à 2. La suite standard utilise des fichiers GGUF synthétiques et des durées simulées.

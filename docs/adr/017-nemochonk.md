# 017 — NemoChonk Nano IQ3_XXS sur deux GPU

Le fichier texte fait 36,1 Gio et le projecteur BF16 3,1 Gio. Les deux cartes totalisent environ 36 Gio avant les réservations de Windows, le cache et les espaces de calcul. Le profil cible la RTX 3090 et la RTX 4070 SUPER de cette machine. La simulation reste le choix initial. NemoChonk fonctionne aussi en [Atelier](018-commandes-discussion.md).

## Moteur local

Le serveur b13368 rejette l’architecture `nemochonk`. Le serveur b13465 la reconnaît, mais son dossier local ne contient pas les DLL cuBLAS, cuBLASLt et CUDA Runtime 13. La commande `llama-server.exe --list-devices` n’y détecte alors aucune carte. Le profil ajoute le répertoire CUDA 13.5 de b13368 au PATH du seul processus enfant. Les exécutables et les pilotes installés restent inchangés. Le serveur écoute sur 127.0.0.1 et le port annoncé sous le nom localhost est joint par cette adresse IPv4.

## Placement mesuré

Rust privilégie deux cartes distinctes avec au moins 22 100 et 10 000 Mio disponibles après déduction de la marge de 1 024 Mio sur chacune. Le choix explicite d’une carte unique bloque ce profil. Les UUID ordonnés dans [CUDA_VISIBLE_DEVICES](https://docs.nvidia.com/cuda/cuda-programming-guide/05-appendices/environment-variables.html#cuda-visible-devices) garantissent que CUDA0 désigne la grande carte. L’ordre CUDA initial sur cette machine est inversé par rapport à nvidia-smi.

Le [placement par couches de llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/docs/multi-gpu.md) utilise les proportions 29 et 13. Les blocs ont des tailles différentes. Par défaut, le [serveur b13465](https://github.com/ggml-org/llama.cpp/blob/b13465/tools/server/README.md) garde les poids des experts des 9 premiers blocs en RAM en texte et des 13 premiers en vision. Cette différence libère la place du projecteur sur CUDA0.

### Quand la mémoire libre fluctue

Sur Windows, un relevé de 23 077 Mio libres sur la RTX 3090 suffisait à bloquer le démarrage pour un déficit de 47 Mio. Pour le profil IQ3_XXS à 22 100 Mio, l’adaptateur propose deux placements supplémentaires avec `--n-cpu-moe`. Les experts des blocs 9 et 10 en texte ou 13 et 14 en vision pèsent chacun 1 176 Mio dans le GGUF installé. On retient un gain prudent de 1 024 Mio par bloc sur la première carte. Rust choisit le plus petit nombre de blocs compatible avec les deux budgets. Le seuil de la seconde carte et les deux marges de sécurité restent inchangés. Un budget de profil personnalisé conserve le placement initial.

Avec 23 021 Mio libres au départ et une marge de test portée à 1 280 Mio, le modèle texte a démarré avec 10 blocs en RAM en 22,3 s et a répondu correctement à un calcul simple. Il restait 2 436 et 2 028 Mio libres. Le transfert en RAM peut réduire le débit. Le contrôle de VRAM après chargement reste obligatoire.

La fenêtre unique passe de 49 152 à 98 304 tokens. Les 4 096 tokens réservés à la réponse laissent 94 208 tokens pour l’entrée, les instructions, les images et les outils. Le bureau accepte jusqu’à 88 000 octets UTF-8 par message pour ce profil, y compris à la reprise d’un brouillon. Cette limite tient compte du budget conservateur du moteur. L’Atelier peut utiliser le reste de la fenêtre pour les appels d’outils.

L’en-tête du GGUF indique `nemochonk.nextn_predict_layers = 1`. Le serveur b13465 ignore les tenseurs de prédiction du bloc 40 sans `--spec-type draft-mtp`. Le [MTP intégré](https://github.com/ggml-org/llama.cpp/blob/master/docs/speculative.md) reste désactivé en texte et en vision après les mesures ci-dessous.

La CLI vérifie la hausse de VRAM et la marge résiduelle sur les deux cartes après chargement. Le bureau affiche une jauge par carte. Les mesures portent sur toute la carte et peuvent inclure d’autres applications. Le changement de modèle ferme uniquement le serveur de la session.

## Débit de génération sur cette machine

Avec b13465, chaque essai commence par un préchauffage de 256 tokens. Deux requêtes courtes suivent, une explication en français et un module Rust, avec les graines 42 et 43. Chacune produit 256 tokens, raisonnement compris. Le débit global suit le calcul de llama.cpp sur les deux durées de décodage, hors chargement et traitement du prompt. Les tailles ci-dessous correspondent aux fenêtres allouées.

| Fenêtre | Répartition | Blocs avec experts en RAM | MTP | Tokens/s |
|---:|:---:|---:|:---|---:|
| 49 152 | 30/12 | 10 | Une proposition | 28,0 |
| 49 152 | 30/12 | 10 | Désactivé | 45,5 |
| 49 152 | 29/13 | 9 | Désactivé | 48,9 |
| 98 304 | 29/13 | 9 | Désactivé | 49,0 |

À placement identique, le serveur a accepté 145 propositions sur 254 et le débit a baissé de 38 %. Le profil conserve donc la répartition 29/13 sans MTP. Le débit peut varier avec le contenu et le remplissage de la fenêtre.

## Vérification facultative sur cette machine

- À 98 304 tokens sans MTP, le serveur a chargé le texte en 22 s. Un appel direct à `/completion` avec un document synthétique de 51 233 tokens a retrouvé le code initial sans troncature. Il restait alors 1 556 et 1 998 Mio libres sur les deux cartes.
- Après compilation, `cargo test --offline --locked -p assistant-desktop nemochonk_reads_pasted_picture_in_chat -- --ignored --nocapture` envoie une image synthétique via WebView2 et vérifie les formes, leurs couleurs et les deux GPU. La base est en mémoire.

La suite standard teste les budgets, le caractère distinct des cartes et les arguments du serveur sans lancer le modèle.

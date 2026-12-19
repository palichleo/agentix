# ADR 006 — Dialogue audio direct et voix des modèles texte

Décision du 16 décembre 2026.

Les choix actuels de rendu et de profils vocaux sont décrits dans l’[ADR 009](009-bureau-markdown.md).

## Deux parcours explicites

Les commandes texte gardent leur fonctionnement. Le lancement vocal interactif exige un terminal. Un fichier et un contrôle synthétique suivent des branches distinctes qui n’ouvrent ni le micro ni la sortie sonore. La CLI lance les [processus enfants avec Node](https://nodejs.org/download/release/v22.16.0/docs/api/child_process.html#child_processexecfilefile-args-options-callback) sans shell, avec une liste limitée de variables d’environnement. Une interruption arrête le processus enfant et les tâches en cours.

### Dialogue simultané

`voice` utilise le contrat `DialogueProvider`. [Haru 4B](https://huggingface.co/higurashi-ai/Haru-4B) produit sa propre voix et le texte de ses interventions. L’adaptateur utilise [speech.cpp](https://github.com/nyosegawa/speech.cpp/blob/main/docs/models/haru.md) 0.18.0, installé sur la machine. Avant le lancement, il vérifie que le GGUF existe, puis lit avec `speech info` la famille, le type de dialogue et la prise en charge du français. Passer un identifiant de catalogue pourrait provoquer un téléchargement. Seul un chemin de fichier local est admis.

En direct, `speech talk --live` assure le préchauffage GPU, la capture, la conversion audio et la restitution. Une première intervention de Haru indique quand commencer. Une trame contient 3 200 échantillons mono à 24 kHz. Un retard accumulé d’une seconde peut interrompre le dialogue. La durée maximale réserve de la mémoire dès le démarrage. Le profil de cette machine la fixe à dix minutes. Le choix du périphérique Vulkan appartient au profil de speech.cpp. Les indices CUDA de llama.cpp ne lui sont pas transmis.

La sortie texte ne constitue pas une transcription de l’utilisateur. Le dialogue reste isolé de SQLite, du routeur de texte et des outils. Le modèle de base peut se répéter ou produire une réponse incohérente. La fin de la session libère l’historique de Haru. Aucun deuxième modèle n’est chargé par cette commande.

Sur WAV, la réponse suit la durée de l’entrée. Pour un fichier utilisateur, [FFmpeg](https://ffmpeg.org/ffmpeg-filters.html#apad) décode localement le WAV, ajoute 5,5 secondes au début et 10 secondes à la fin, dans la limite de la session. La copie de travail est supprimée même si le calcul échoue. La question de contrôle synthétique contient déjà les pauses. Les modes fichier et contrôle écrivent la voix du modèle seule.

### Dialogue à tour de rôle

`local voice` utilise le contrat `SpeechIO` avec la [reconnaissance française](https://learn.microsoft.com/en-us/dotnet/api/system.speech.recognition.speechrecognitionengine) et la [synthèse française](https://learn.microsoft.com/en-us/dotnet/api/system.speech.synthesis.speechsynthesizer) de Windows. Le code PowerShell est fixe. Le texte à lire est fourni par l’entrée standard en UTF-8. La reconnaissance rend la main avant le lancement de la tâche. La synthèse ne reçoit que la réponse finale après validation transactionnelle. Le tour suivant commence une fois la lecture terminée.

La transcription est soumise avec `allowCode: false`, en dehors du traitement des commandes de la CLI. Les échanges interactifs suivent les règles ordinaires de la mémoire, avec le statut non vérifié. Les essais sur fichier et les contrôles utilisent une base en mémoire et désactivent l’intégration de code.

## Vérification

Rust contrôle les réponses WAV mono PCM16 produites par les adaptateurs, leur durée, leur pic et la présence d’au moins 10 ms cumulées de signal au-dessus d’environ −40 dBFS. Ce test écarte notamment un fichier silencieux ou un clic isolé. Il ne valide ni le sens ni l’intelligibilité de la réponse. La suite standard utilise des fichiers factices et des adaptateurs injectés. Elle couvre notamment la séparation du direct, l’annulation, les permissions et le nettoyage.

L’[ADR 008](008-voix-haru.md) ajoute une référence de voix, le contrôle du signal après la question et la détection de saturation prolongée.

### Essais sur la RTX 4070 SUPER

Le F16 de 10,56 Go reste intact. Une copie de travail a été élargie en F32, format d’entrée requis par `speech quantize`, puis convertie localement en Q8_0 (6,62 Go). L’élargissement n’ajoute aucune précision aux poids de départ. Le fichier intermédiaire a été retiré. Le Q8_0 local n’est pas garanti identique à une quantification faite à partir des poids F32 d’origine.

La comparaison utilise le [protocole worker 4](https://github.com/nyosegawa/speech.cpp/blob/main/docs/worker.md) après le signal `ready`, en excluant la première trame générée avant l’entrée. Sur quatre passages à débit libre de 138 trames (18,4 s), le F16 a pris de 24,9 à 29,3 s et le Q8_0 de 3,1 à 3,4 s. Le F16 reste disponible sur fichier. Le direct et le contrôle utilisent le Q8_0.

Pour un essai séparé, le worker préchauffé a reçu une trame PCM16 toutes les 133,3 ms. Sur les 138 trames de la question française et des silences, le délai mesuré entre l’envoi et le retour correspondant était de 42,9 ms en médiane, 46,8 ms au 95e centile et 54,2 ms au maximum. Ce délai exclut le temps de constitution des trames, la carte son, la latence des périphériques et les pauses du modèle. La mesure ne garantit pas une session complète ou une autre charge GPU.

Haru a répondu à une question synthétique sur l’audibilité. Avec MiMo et DeepSeek, la dictée d’une question sur la capitale française a conduit aux réponses orales attendues sur fichier. Aucun essai n’a ouvert le micro de l’utilisateur ni déclenché de lecture sur ses haut-parleurs.

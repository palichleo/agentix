# ADR 008 — Stabiliser le timbre de Haru et comparer le direct à une réponse sur fichier

Décision du 16 décembre 2026.

Les choix actuels de rendu et de profils vocaux sont décrits dans l’[ADR 009](009-bureau-markdown.md).

## Profil commun

Des artefacts étaient déjà audibles dans les WAV de Haru avant toute lecture physique. Ils apparaissaient avec les deux précisions. [speech.cpp 0.18.0](https://raw.githubusercontent.com/nyosegawa/speech.cpp/v0.18.0/docs/models/haru.md) permet de fixer une voix de référence. Sans référence, Haru génère lui-même un timbre. L’adaptateur transmet le même bloc `voice` en direct, en contrôle et sur fichier. Il emploie la valeur de guidage par défaut du modèle (1,5), une présentation française courte et la graine 42. La précision affichée vient de `speech info`. Elle peut différer du nom du fichier.

Après comparaison de trois voix synthétiques françaises de Windows, la référence Microsoft Paul a donné le timbre le plus stable à l’écoute sur cette machine. Elle est conservée localement dans `data/voice/models/Paul-fr.voice.gguf`. Les données de voix, les modèles et les captures restent hors du dépôt. Le profil local peut omettre entièrement le bloc `voice`. Un bloc mal formé ou une référence absente provoque une erreur. La compatibilité du codec est vérifiée par speech.cpp.

Pour préparer une autre référence, partir d’un WAV propre d’au moins trois secondes, avec une seule voix dont l’utilisation est autorisée. Avec des chemins absolus locaux, exécuter par exemple la commande suivante en adaptant les trois fichiers.

```powershell
& 'F:/AI/speech.cpp/speech.exe' voice 'F:/Haru-4B-F16.gguf' 'F:/voix/source.wav' 'F:/voix/reference.voice.gguf'
```

Renseigner le chemin de sortie dans `voice.file`, un identifiant simple dans `voice.name` et `male` ou `female` dans `voice.gender`. Le moteur de dialogue reste Haru. Windows ne lit pas le texte de Haru avec sa propre synthèse.

## Contrôle et écoute

- La CLI `npm run voice -- check` enregistre une question synthétique et la réponse dans un nouveau dossier. Aucun micro ni haut-parleur n’est ouvert.
- Sur la page de Haru, **Écouter sans micro** lance le même contrôle. Rust refuse la commande sur une autre page et refuse tout chemin fourni par la vue. L’aperçu utilise un dossier temporaire. Après vérification, un processus Windows lit uniquement le WAV de réponse avec [SoundPlayer.PlaySync](https://learn.microsoft.com/en-us/dotnet/api/system.media.soundplayer.playsync?view=netframework-4.8.1). La fin de l’essai ou son annulation entraîne le nettoyage des deux fichiers. Aucun tour n’est envoyé à la mémoire.
- **Démarrer la conversation** reste la seule action du bureau qui lance le direct. La lecture en continu reste assurée par `speech talk --live`. Un essai propre au casque suivi de coupures uniquement en direct justifie de contrôler séparément l’entrée micro, la charge de la carte et la restitution en continu.

La question de contrôle réserve neuf secondes de silence à la fin. Pour écarter un simple bonjour initial, Rust exige au moins 100 ms cumulées de signal au-dessus d’environ −40 dBFS dans cette fenêtre. Il compte aussi les échantillons aux bornes PCM16 et la plus longue séquence consécutive. Le contrôle échoue dès 1 ms consécutive à pleine échelle. Ces seuils sont des indicateurs de signal. Un bruit assez fort ou un monologue prolongé peut satisfaire le premier seuil. L’intelligibilité et la justesse des réponses restent à évaluer à l’écoute.

## Mesures locales sur RTX 4070 SUPER

Deux questions synthétiques identiques ont été présentées à chaque variante sur Vulkan0. Le [worker](https://raw.githubusercontent.com/nyosegawa/speech.cpp/v0.18.0/docs/worker.md) préchauffé a reçu à débit libre 191 trames de 3 200 échantillons à 24 kHz, soit 25,47 s d’entrée utile. La première trame produite avant l’entrée est exclue du chronométrage. Les WAV de sortie durent 25,60 s. Une seule instance était chargée par mesure.

| Profil avec Paul | Taille du GGUF | Temps de calcul | Débit relatif au temps réel |
| --- | ---: | ---: | ---: |
| Q8_0 | 6,62 Go | 4,75 s | 5,36 × |
| F16 | 10,56 Go | 36,36 s | 0,70 × |

Pour ce signal, le WAV du worker Q8_0 était identique octet par octet à celui de l’adaptateur `speech talk`. Le Q8_0 reste sélectionné pour le direct et les contrôles. Le F16 d’origine reste disponible pour le traitement sur fichier. La différence de taille sur disque ne mesure pas directement la mémoire vidéo disponible pour un autre modèle.

Lors d’un essai séparé avec une entrée synthétique à 44,1 kHz envoyée au rythme réel, le Q8_0 a traité 339 trames en 45,28 s. Le premier intervalle de sortie a atteint 296 ms. La médiane des intervalles était de 133,4 ms et le 95e centile de 141,3 ms. Deux instances concurrentes sur la même carte ont entraîné des retards de plusieurs secondes. La mesure exclut les périphériques physiques et ne permet pas d’attribuer les coupures d’un appel antérieur à une cause unique. Le modèle a parfois confondu des interlocuteurs sur quatre tours, une limite à distinguer du débit audio.

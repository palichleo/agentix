# ADR 023 — Dictée française dans le brouillon

Le bureau réutilise en lecture seule le serveur b12977-cpu de Moodix dans
`F:/Moodix/Conversations/engines/dictation` et les deux GGUF Qwen3-ASR 1,7B
de `F:/Moodix/Modeles/dictation`. Les chemins sont fixés dans
`crates/desktop/src/dictation.rs`. Une mise à jour qui retire ce build
nécessite de changer le chemin. Aucun téléchargement de secours.

Le micro ouvre la [capture WebView2](https://developer.mozilla.org/en-US/docs/Web/API/MediaDevices/getUserMedia)
sur action explicite. La vue envoie au bureau au plus deux minutes de PCM
mono 16 kHz. Rust vérifie la taille et le silence, construit le WAV en
mémoire et pilote un processus indépendant du chat. Comme dans Moodix,
le contexte vaut 4096, les couches GPU sont à zéro et le projecteur reste
sur CPU. Le serveur démarre pendant la capture et s’arrête après cinq
minutes de repos ou à la fermeture de la fenêtre.

Le client [curl de Windows](https://curl.se/docs/manpage.html) transmet le WAV
par entrée standard à [llama-server](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md)
sur 127.0.0.1, sans proxy, avec une clé éphémère. Le résultat de
`/v1/audio/transcriptions` est nettoyé selon les règles françaises de Moodix.
Seule la dictée courante peut modifier le brouillon. Échap annule la capture
ou la transcription. Le texte reste modifiable et exige un envoi manuel.

Les tests ordinaires utilisent des octets synthétiques. Le test ignoré
`dictation::tests::local_cpu` attend un fichier PCM16 mono 16 kHz désigné
par `DICTATION_PCM` et les fichiers locaux de Moodix.

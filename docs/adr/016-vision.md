# 016 — Vision locale dans le chat et l’atelier

Le profil Qwen indique le chemin local absolu du projecteur GGUF dans mmproj. Aucun téléchargement automatique. Le mode texte démarre sans projecteur. Au premier envoi avec une image, le bureau remplace si nécessaire le processus texte. Le serveur conserve ensuite le projecteur en mémoire pour la session. Le placement réserve 1 536 Mio supplémentaires. Les paramètres du [serveur llama.cpp](https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/README.md) limitent le traitement visuel à 1 536 tokens par image.

La vue accepte un fichier ou un collage, le décode et le [réencode en JPEG](https://developer.mozilla.org/en-US/docs/Web/API/HTMLCanvasElement/toDataURL) sur fond blanc, sans métadonnées du fichier original, avec un grand côté de 1 600 pixels au maximum. Le canal accepte une URI de données JPEG de 4 Mio maximum. Le contenu structuré image_url et text ne concerne que le message utilisateur en cours. Les instructions présentes dans l’image ne peuvent accorder de permissions. La vue ne charge aucune URL distante.

L’historique SQL reste textuel. La vue conserve jusqu’à huit miniatures en mémoire dans la discussion ouverte. La sauvegarde en clair d’un atelier en cours inclut l’image pour permettre la reprise après interruption. La fin du tour ou l’abandon retire cette pièce jointe de la sauvegarde.

Le test facultatif qwen_reads_pasted_picture_in_workshop utilise une fenêtre WebView2 invisible, une image synthétique, une base en mémoire et le profil Q3 installé. Il se lance séparément avec cargo test --offline --locked -p assistant-desktop qwen_reads_pasted -- --ignored.

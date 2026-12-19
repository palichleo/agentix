# ADR 009 — Réponses Markdown et suspension du direct

Décision du 16 décembre 2026.

## Rendu des réponses

La vue affichait le Markdown brut des réponses. Le comportement de Moodix, notamment les blocs de code ouverts pendant la génération et les listes écrites sous une ligne de texte, sert de référence. Le bureau utilise une implémentation Rust locale qui ne requiert aucune dépendance nouvelle.

Le module `crates/desktop/src/markdown.rs` produit un arbre de texte et d’éléments de présentation. Il couvre les titres, les emphases, le texte barré, le code en ligne et délimité, les listes ordonnées et imbriquées, les séparateurs, les tableaux avec alignement, les citations et les liens simples. Ce sous-ensemble ne vise pas la conformité intégrale à CommonMark. La profondeur d’imbrication est bornée.

Rust accumule les fragments de la réponse en cours et limite les mises à jour intermédiaires à une toutes les 40 ms. La réponse finale et les échanges relus dans SQLite suivent le même traitement, sans limitation de fréquence. La fin de tâche, une annulation ou un changement de session libère le brouillon. Le numéro de processus permet d’écarter les événements tardifs. Seul le texte original est conservé en base, avec les mêmes règles de provenance et d’invalidation.

La vue TypeScript crée des nœuds DOM à partir d’une liste fermée de balises. Les chaînes de texte, y compris le HTML et les noms de langage, ne sont jamais interprétées comme du code. Les images se limitent à leur légende et les adresses HTTP ou HTTPS sont visibles sans navigation. Une action explicite permet de [copier du texte](https://developer.mozilla.org/en-US/docs/Web/API/Clipboard/writeText). La saisie de l’utilisateur, ses notes, la CLI et les transcriptions restent littérales.

## Voix

Cette décision remplace les choix de profils actifs des ADR 006 à 008. Les mesures de débit ne prédisaient pas la satisfaction à l’écoute. L’utilisateur a écarté le Q8, la voix de référence Paul et la lecture Windows des réponses des modèles texte. Le profil actif conserve le seul poids FP16. Les anciens fichiers restent sur disque. Le nom `liveFile` est ignoré et le [type des poids de Haru](https://raw.githubusercontent.com/nyosegawa/speech.cpp/v0.18.0/docs/models/haru.md) doit être confirmé par `speech info` avant une génération.

La CLI et le bureau refusent le direct tant que `liveEnabled` ne vaut pas explicitement `true`. Le bureau suspend aussi l’aperçu. La reprise avec la RTX 4090 nécessitera une vérification du périphérique et du débit. Aucun changement de carte ne déclenche seul une activation.

MiMo et DeepSeek restent disponibles en discussion écrite. Le contrat injectable des tours de parole conserve ses tests de permissions et d’annulation. Le chemin de synthèse Windows destiné à lire les réponses a été retiré. Seule une question fixe de diagnostic peut être [synthétisée dans un fichier](https://learn.microsoft.com/en-us/dotnet/api/system.speech.synthesis.speechsynthesizer.setoutputtowavefile?view=netframework-4.8.1) sur demande. Les réponses aux essais sur WAV sont produites par Haru.

# 020 — Lectures réversibles et contexte progressif

Cette décision complète l’ADR 015. La CLI mesure le contenu des nouveaux messages via le [tokenizer local de llama.cpp](https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/README.md#post-tokenize-tokenize-a-given-text). Elle mémorise le résultat par identité de message et réserve une marge pour le gabarit. Le compteur de la génération précédente complète cette estimation. Les fournisseurs sans tokenizer conservent le repli prudent en octets.

Rust prépare en arrière-plan un index des fichiers de plus de 6 000 octets au début de la demande. Les termes de la demande classent les lignes et leurs voisins. La sélection est lexicale et peut manquer des dépendances. Les extraits sont numérotés et plafonnés. Un changement de fichier invalide son extrait immédiatement. Le calcul à la demande reste disponible si la préparation est inachevée.

Une lecture identique renvoie une référence. restore_read retrouve le texte complet et signale les versions obsolètes. Les 64 dernières versions lues sont conservées dans la limite de 2 Mio de texte par brouillon. Une référence expirée exige une nouvelle lecture. Le journal de reprise inclut ces archives locales, sans validation ni autorisation supplémentaire.

Le filtrage précède l’ajout au contexte. Le préfixe reste inchangé pendant la croissance ordinaire. Une compression globale peut invalider une partie du cache. Les groupes outil/réponses restent entiers. Le journal de compression réintroduit automatiquement les références récentes et des extraits encore valables. Aucun plafond d’étapes ni modèle supplémentaire.

Le test facultatif bench_context_q3 exige BENCH_SOURCE égal à l’identifiant d’une copie compatible avec la tâche CSS et les sorties TypeScript compilées. BENCH_RAW_READS=1 désactive la sélection et la déduplication pour le témoin uniquement dans le binaire de test. Les deux variantes utilisent la même comptabilité de tokens. Le test vérifie l’intégralité du fichier et l’absence de modifications annexes. Les copies de mesure restent séparées de la version sélectionnée.

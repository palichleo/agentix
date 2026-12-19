# 019 — Suivi de l’Atelier

Pendant une demande en Atelier, la scène de travail occupe la place de la discussion. La demande et le dernier message du modèle restent au-dessus de l’outil courant. Chaque zone défile indépendamment. À la fin, la discussion reprend avec la réponse mise en forme et la carte du brouillon.

Le volet Activité conserve les étapes par discussion. Une sélection fige l’étape consultée sans arrêter la génération. Le retour au direct affiche la dernière opération. Après la fin, le même bouton revient à la discussion. Le mécanisme de reprise du brouillon garde son journal court.

## Conservation locale

La migration ajoute deux tables au journal SQLite v2 sans changer le format des tables existantes. Les anciennes versions peuvent continuer à ouvrir la même base. Le bureau associe chaque exécution à l’identifiant créé par l’orchestrateur. Une exécution interrompue garde son propre libellé et reste accessible dans les discussions récentes. À la validation du tour, la transaction remplace le libellé temporaire par les références à la question et à la réponse. Leur invalidation masque les étapes et leur suppression les efface en cascade.

Les résultats d’outils peuvent contenir du code privé. Les étapes et le raisonnement transmis restent en clair dans la base locale, hors de l’index de rappel et des instructions du modèle. Chaque action est sauvegardée dans l’ordre. Le texte en cours est regroupé par bloc et actualisé toutes les 500 ms pendant la génération, au changement de bloc et à la fermeture normale. Un aperçu d’écriture remplace le précédent jusqu’à l’appel de l’outil. La réouverture reconstruit uniquement les éléments de consultation, sans exécuter d’action ni réinjecter les données dans la discussion.

L’adaptateur sépare les fragments de texte, le champ facultatif `reasoning_content` du [serveur llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) et les arguments d’écriture en construction. Le canal d’aperçu ne sert qu’à l’affichage. La vue insère ces données comme texte. Rust peut compléter une chaîne JSON inachevée pour en extraire un aperçu. Seule la boucle d’outils habituelle peut lancer un appel après validation du flux et vérification des permissions.

Le résultat de l’outil provient de la copie en mémoire. Rust compare les lignes avant et après l’action et compte les fichiers différents des sources de départ. Le nombre peut donc diminuer si le modèle rétablit un fichier. Consulter une étape ne relance aucun outil et n’active aucune version.

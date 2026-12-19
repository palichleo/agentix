# 018 — Commandes de discussion et mesures en direct

Le volet gauche regroupe les discussions et les paramètres de mémoire. Le sélecteur de la saisie reste la source du choix du modèle texte. Haru utilise un processus séparé. Le bouton micro ouvre les commandes vocales et seul le démarrage explicite de l’appel active le micro.

L’Atelier conserve le modèle texte sélectionné, y compris lors de la reprise d’un brouillon. La simulation et Haru ne peuvent pas lancer d’outils. Les réglages de placement des experts et de calibration MTP restent propres à chaque profil. Les permissions passent par la même liste d’outils et les écritures restent limitées au brouillon. Le fonctionnement dépend de la capacité du modèle à produire des appels correctement structurés.

Le bureau demande au [serveur llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) les mesures par token avec `timings_per_token`. Le débit affiché est la moyenne de génération fournie par le serveur pour l’appel en cours. Les fragments textuels et les données de raisonnement ne servent jamais d’unité de mesure. Le canal privé transmet au plus dix mises à jour intermédiaires par seconde et le bilan final. Ces mises à jour ne sont pas écrites dans le journal.

Rust additionne le préfixe en cache, les tokens d’entrée traités et les tokens générés. Le bilan final utilise directement les compteurs d’usage dont l’entrée comprend déjà le cache. La limite vient du profil. Chaque étape de l’Atelier a sa propre fenêtre, y compris après compression. Les arguments d’un outil sont assemblés par index et validés après la fin du flux avant toute exécution. Une annulation ou une fin incomplète interdit l’exécution des fragments reçus.

# ADR 001 — Rust pour le moteur, TypeScript pour les entrées et sorties

Décision retenue pour la phase 1.

La [décision 004](004-memoire-native.md) actualise le démarrage, le protocole et la répartition des responsabilités après migration de SQLite.

## Pourquoi

L’application doit pouvoir remplacer les modèles sans changer sa personnalité, ses règles de décision, ses souvenirs ou les interfaces utilisateur. La priorité donnée à Rust concerne les traitements réutilisables par plusieurs interfaces. La première CLI et les interfaces asynchrones restent en TypeScript strict.

## Limites des modules

- `assistant-engine` est une bibliothèque Rust. Elle choisit le modèle selon l’intention, les modalités et la priorité, puis le conserve pour la tâche. Elle prépare la requête lexicale, classe les souvenirs, réserve un budget, construit les épisodes et raisonne sur la VRAM de chaque carte.
- `assistant-native` héberge cette bibliothèque pour la durée de la CLI. Les échanges utilisent une ligne JSON par requête et réponse avec un identifiant. Le processus ne reçoit aucune adresse HTTP, clé API ou permission via les souvenirs. La sonde matérielle s’exécute séparément, à la demande.
- `packages/native` expose des promesses corrélées et borne l’attente du processus. Les appels HTTP ont leurs propres délais et n’occupent pas le moteur de décision. Les agents accèdent aux fournisseurs par injection. Seule la composition de la CLI connaît les implémentations.
- Les modules TypeScript sont des projets composites avec leurs propres références. Les alias Node pointent vers les sorties compilées. Cette organisation fonctionne sans génération de liens symboliques entre dossiers. Le script d’architecture vérifie les imports, les références et les cycles internes.

Les composants démarrent dans l’ordre mémoire, moteur, orchestrateur. L’arrêt suit l’ordre inverse, y compris si un composant échoue au démarrage. La tâche se libère sur erreur ou annulation. Après un succès, le moteur produit un seul échange avec les identifiants des sources retenues. Le journal enregistre l’échange et les deux derniers événements ensemble avant notification.

## Conséquences

Un seul programme à démarrer, un processus natif interne, aucun port ouvert par défaut. Une copie JSON des données sélectionnées franchit la frontière des langages. Le protocole est privé et compilé en même temps que le client. Les tests d’intégration couvrent son comportement réel. Un serveur ou une interface graphique pourra réutiliser les mêmes composants.

Le projet utilise le compilateur TypeScript local verrouillé et les déclarations Node disponibles hors ligne. Les types Node 24 couvrent certaines API plus récentes que le runtime 22.16 testé. Toute nouvelle dépendance à une API Node doit être vérifiée sur le runtime minimal. L’accès SQLite reste le premier candidat à une migration vers Rust lorsque le pilote pourra être compilé et comparé ici.

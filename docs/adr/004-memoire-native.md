# ADR 004 — Journal SQLite, tâches et sondes en Rust

Décision du 14 décembre 2026. Cette évolution complète les ADR 001 et 002.

## Répartition

Le même processus Rust héberge le moteur et la connexion SQLite pendant toute la session. Il démarre avant l’orchestrateur Node et se ferme après la fin des tâches. Il communique par lignes JSON sur les flux standard.

- `assistant-engine` reçoit le contrat Rust `Journal` par injection. Il prépare la requête, classe les souvenirs, réserve le budget des libellés, assemble le message commun aux deux intégrations et construit les événements et les épisodes. Le contrat du moteur autorise le rappel et l’enregistrement des échanges. La confirmation d’une note relève d’une commande distincte de l’utilisateur.
- `assistant-memory` fournit le journal via [rusqlite et SQLite embarqué](https://github.com/rusqlite/rusqlite#notes-on-building-rusqlite-and-libsqlite3-sys). Il gère les migrations, les liens de provenance, les révisions, la recherche [FTS5](https://www.sqlite.org/fts5.html) et l’oubli. Les deux requêtes de rappel lisent le même instantané. Seuls les souvenirs sélectionnés traversent la frontière avec Node.
- `assistant-native` relie ces composants et affecte les dates aux commandes. Les durées utilisent une horloge monotone. Deux appels séparés relèvent le CPU et la RAM via [sysinfo](https://docs.rs/sysinfo/0.40.5/sysinfo/struct.System.html) et les cartes NVIDIA via `nvidia-smi`. Un délai du pilote graphique laisse le relevé CPU et RAM disponible.
- La CLI, les contrats de fournisseurs, le transport HTTP, les signaux d’annulation et les abonnements restent en TypeScript strict. Les [sous-processus Node](https://nodejs.org/download/release/v22.16.0/docs/api/child_process.html#child_processspawncommand-args-options) reçoivent une liste limitée de variables système. Les clés des fournisseurs restent côté Node. Sous Windows, NVML a besoin de `ProgramFiles` sur la machine testée.

## Protocole privé

Le client `NativeEngine` expose le journal asynchrone et remplace l’ancien module interne `#memory`. La CLI conserve ses commandes. Les agents reçoivent le message prêt à transmettre dans `job.prompt`. La simulation utilise le premier extrait retenu, borné à 180 caractères Unicode.

1. `create` associe la session à la tâche et enregistre la réception de la demande. Une annulation immédiate reste visible.
2. `prepare` choisit l’agent et le modèle, consulte le journal et fige les identifiants des sources. Le processus Rust reste disponible pendant les appels aux fournisseurs.
3. `progress` persiste chaque étape avant sa publication. Node attend les écritures en cours avant de transmettre le résultat final. Une notification tardive du fournisseur est ignorée après son retour.
4. `complete` reçoit le texte et les éventuels compteurs de tokens. Le moteur construit l’échange. Le journal vérifie de nouveau les sources dans la [transaction d’écriture](https://www.sqlite.org/lang_transaction.html) qui enregistre les deux épisodes, leurs liens et les événements de succès. Une source invalidée, oubliée, future ou appartenant à une autre session fait annuler cette transaction.
5. `terminate` libère la tâche et consigne une erreur ou une annulation. Dès que Node envoie l’écriture finale, `cancel()` retourne faux car Rust peut déjà avoir enregistré la réponse.

## Reprise des données

Le schéma reste en version 2. Une base v2 conserve ses tables, ses identifiants et son index. Une base neuve ou v1 passe par `schema.sql` sous `BEGIN IMMEDIATE`. Les déclencheurs et l’index FTS sont reconstruits dans la même transaction. Toute version inconnue est refusée avant modification du schéma. Les tests de compatibilité créent des bases temporaires avec l’[ancien pilote Node](https://nodejs.org/download/release/v22.16.0/docs/api/sqlite.html), puis vérifient également leur intégrité après écriture par Rust.

## Mesure locale et limites

Sur Windows x64, une seconde connexion a gardé un verrou d’écriture pendant 200 ms. Un minuteur Node de 10 ms a été armé juste avant l’appel à `remember`. Les valeurs ci-dessous sont les médianes de cinq essais par pilote sur une base temporaire, hors démarrage.

| Pilote | Déclenchement du minuteur | Fin de l’écriture |
| --- | ---: | ---: |
| Ancien pilote synchrone Node | 237 ms | 236 ms |
| Processus Rust avec rusqlite | 10 ms | 237 ms |

Cette mesure concerne la disponibilité de la boucle Node pendant l’attente du verrou. Les écritures restent sérialisées. Une commande SQLite peut encore retarder les commandes suivantes du même processus natif. Le délai d’attente configuré pour SQLite est de trois secondes. Les essais ne mesurent ni le débit d’un modèle ni la latence d’inférence.

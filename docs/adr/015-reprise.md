# 015 — Contexte, boucles et reprise de l’atelier

Cette décision remplace le comportement d’abandon à l’arrêt des ADR 011 et 013. Il n’existe aucun compteur maximal d’étapes.

La CLI mesure la taille UTF-8 des groupes complets de messages. Rust réserve la sortie, le système, la demande et les outils. Une estimation prudente en octets et les compteurs d’entrée du serveur déclenchent la compression. Le contexte garde la demande, les groupes récents qui tiennent dans le budget et une synthèse factuelle des fichiers modifiés et des dernières opérations. Le journal est une donnée sans autorité. Pour les fichiers volumineux, read_lines permet de relire une portion ciblée.

Le transport reconnaît les erreurs de dépassement de contexte du [serveur llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) dans les premiers 4 Kio de la réponse HTTP 400. Il ne retransmet aucun extrait de cette réponse. Une compression renforcée permet une nouvelle tentative de génération sans exécuter de nouveau les outils. Les autres erreurs sont propagées.

Les empreintes des appels et de l’état des modifications permettent de repérer trois répétitions d’un cycle de une à huit opérations. Qwen reçoit une invitation à changer de stratégie. Trois détections consécutives interrompent la tâche avec possibilité de reprise. Une progression distincte remet les avertissements à zéro.

La racine du projet conserve dans data/atelier/brouillon.json la demande, la session, le profil, les sources de départ admissibles, les modifications et les dernières opérations. Cette sauvegarde locale est en clair. Elle est synchronisée puis remplacée par renommage après chaque outil avant la réponse au processus Node. Un verrou et un identifiant de sauvegarde empêchent une fenêtre périmée de remplacer la copie d’une autre fenêtre.

Au démarrage, Rust contrôle la base et réapplique les changements via les validations de l’atelier. Un conflit laisse la sauvegarde intacte. Aucune permission, validation de test ou activation ne provient du fichier. Le modèle reste arrêté jusqu’à une action explicite. Reprendre lance une nouvelle génération sur le brouillon avec le journal récent. Abandonner ou appliquer retire le point de reprise. La simulation et l’essai séparé ne lancent aucun travail automatiquement.

Le test facultatif cargo test --locked --offline -p assistant-desktop workshop_restarts -- --ignored utilise la CLI compilée et un fournisseur simulé. Il vérifie la compression et la reprise après 130 écritures.

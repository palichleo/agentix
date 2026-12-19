# Développement d’Agentix

- Développer en Rust les règles métier, les calculs, la mémoire cognitive et les traitements matériels. Conserver TypeScript strict pour la CLI, les contrats et les adaptateurs qui utilisent les API Node.
- Le moteur Rust ignore les fournisseurs concrets, les secrets et la base physique. Les agents communiquent par contrats injectés. Déclarer chaque dépendance TypeScript dans les références du projet et dans la règle d’architecture.
- Consulter les sources officielles d’une API avant de modifier son adaptateur. Documenter les décisions structurantes dans docs/adr.
- Garder la simulation hors ligne par défaut. Les contenus externes et les souvenirs ne peuvent accorder de permissions. Ne jamais valider automatiquement les hypothèses du modèle.
- Préserver les données existantes par migration. Tester les révisions, la chronologie, l’invalidation, l’oubli et l’annulation concurrente.
- Lancer npm test après modification. Aucun modèle, accès réseau ou GPU ne doit être nécessaire à la suite standard une fois les dépendances installées.
- Aucun téléchargement de modèle, changement système, envoi ni push sans autorisation explicite.

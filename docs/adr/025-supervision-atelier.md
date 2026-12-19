# 025 — Objectif, progression et bilan de l’Atelier

Cette décision complète les ADR 015, 019, 021, 022 et 024. Elle remplace la relance sous le rôle utilisateur de l’ADR 022.

## Incident

Après un fragment d’outil invalide, le modèle a interprété la consigne de récupération comme une nouvelle demande. Il a cherché le code des outils et renvoyé un exemple de test en guise de bilan. L’agent a enregistré le texte comme une réponse réussie. Des lectures différentes avaient aussi prolongé l’exploration sans déclencher le détecteur de cycles exacts.

## Contexte

La demande courante reste l’unique message utilisateur. Le journal local, encodé en JSON et placé avant cette demande, n’accorde aucun droit. Rust conserve un extrait de la dernière écriture effective, la dernière erreur observée et les chemins modifiés. Ce point de reprise reste disponible même si les 24 entrées récentes ont été remplacées. Les champs supplémentaires ont des valeurs par défaut pour les anciens brouillons. Une nouvelle demande distingue les modifications héritées des écritures du tour courant.

Une relance modifie temporairement la consigne système avec une instruction fixe, sans y copier le message d’erreur. Le contexte permanent ne contient ni cette correction ni les appels incomplets. La récupération partage un maximum de deux relances par étape. Elle demande une réflexion instantanée quand le fournisseur la prend en charge. La compression conserve des groupes entiers et la demande.

Les recherches signalent les exemples d’appels JSON reconnaissables par leur emplacement. Une lecture explicite permet encore d’en consulter le texte exact. Les résultats identiques volumineux de recherche, lecture par lignes et restauration sont dédupliqués tant qu’ils figurent dans le contexte.

## Progression

Rust examine au plus les 32 premiers Kio du raisonnement transmis pendant une génération. Une séquence de quatre mots répétée dix fois ou une forte proportion de séquences répétées après 120 mots déclenche une interruption. Le contrôle commence à 512 octets et se répète par tranches d’au moins 256 octets. L’annulation vise la génération courante. Une seule nouvelle tentative directe est possible après cette détection. L’annulation de la tâche par l’utilisateur reste prioritaire.

Le bureau contrôle aussi la similarité entre trois générations successives sans écriture effective. Il compare les ensembles de mots de quatre octets ou plus, avec au moins 32 termes dans la génération courante et un indice de Jaccard de 80 % ou plus. Ces calculs sont temporaires. La chronologie locale continue de conserver les fragments reçus.

| Mode | Passage en réflexion instantanée après | Bilan sans outil après |
| --- | ---: | ---: |
| Instantané | 8 lectures | 16 lectures |
| Médium | 16 lectures | 32 lectures |
| High | 32 lectures | 64 lectures |
| Ultra | 48 lectures | 96 lectures |

Les limites portent sur les opérations réussies sans changement, y compris les écritures à contenu identique. Une vraie modification réinitialise ces compteurs. La douzième génération sans progrès ou trois raisonnements très similaires déclenchent également le bilan. Une reprise manuelle après épuisement du budget de lecture redonne un intervalle. Les tâches qui progressent gardent un nombre ouvert d’étapes.

## Bilan

Le canal privé contrôle chaque génération après les aperçus et avant tout appel d’outil ou enregistrement du tour. Un appel textuel reconnu, une affirmation explicite de modification incompatible avec le brouillon ou certaines annonces de tests sans validation conduisent à une nouvelle demande de bilan sans outil. Les appels reçus pendant cette phase sont refusés. Une erreur persistante interrompt le travail en conservant le brouillon. Une réponse acceptée inclut un état calculé à partir de la copie et de sa révision. La chronologie distingue les tentatives écartées.

Les seuils et les formulations françaises détectées sont des heuristiques. Une tâche complexe peut atteindre le bilan avant la fin. Le contrôle ne démontre ni la pertinence fonctionnelle d’une modification ni le gain de performance attendu. Seul un test de la copie permet de vérifier son fonctionnement.

## Vérification hors ligne

`npm test` couvre les compteurs, les anciennes structures, les relances, les erreurs, les faux appels et l’annulation concurrente. Après compilation, `cargo test --locked --offline -p assistant-desktop workshop_restarts -- --ignored` vérifie le canal Rust et TypeScript avec un fournisseur simulé, 130 écritures, une reprise, une réflexion interrompue et un faux appel rejeté.

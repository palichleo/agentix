# ADR 002 — Mémoire locale versionnée et rappel borné

Décision retenue pour la première mesure de qualité.

La [décision 004](004-memoire-native.md) remplace le pilote Node par un adaptateur Rust tout en conservant le schéma v2 et les règles de rappel.

## Stockage et provenance

[SQLite FTS5](https://www.sqlite.org/fts5.html) fournit la recherche lexicale, le classement BM25 et les transactions dans une seule base. [Node 22.16](https://nodejs.org/download/release/v22.16.0/docs/api/sqlite.html) donne accès à SQLite et FTS5 sur la machine testée. Le pilote Rust rusqlite était absent du cache hors ligne. L’interface Journal isole le stockage du reste de l’application.

La base comporte des sessions, des événements, des souvenirs et les liens vers leurs sources. Les déclencheurs synchronisent l’index de recherche avec les insertions et suppressions. L’historique des versions est accessible à un instant donné via `timeline(session, at)`. Une nouvelle affirmation explicite sous une même clé clôt la précédente et les réponses qui en dépendent. Les sorties de modèle restent non vérifiées grâce au constructeur Rust et à une contrainte SQL.

La suppression suit les liens de dérivation de manière récursive. Les révisions antérieures restent historiques. Si une source est révoquée pendant un appel d’inférence, la transaction finale est refusée. Le journal conserve la trace de l’échec. La détection des contradictions formulées librement reste à développer.

## Construction du contexte

1. Rust transforme la demande en 16 termes distincts maximum. Chaque terme est cité pour protéger la syntaxe FTS.
2. SQLite limite la recherche à la session et à la période de validité. Les 20 meilleurs résultats lexicaux privilégient les notes confirmées, puis BM25 avec poids supérieur sur la clé. Quatre épisodes récents au maximum complètent les candidats sur 30 minutes.
3. Rust écarte la répétition exacte de la question, classe par pertinence lexicale, récence et confirmation, puis déduplique. Il conserve au plus six éléments complets dans 4 096 octets. Une note trop longue est ignorée. La fenêtre déclarée, le prompt, une réserve de formatage et la sortie maximale réduisent encore ce plafond.
4. Le contexte est sérialisé en JSON et marqué comme non fiable. Les identifiants sont associés à la réponse pour permettre l’invalidation. Le nombre de tokens affiché est une estimation conservatrice fondée sur les octets UTF-8. Les compteurs du fournisseur, lorsqu’ils existent, sont enregistrés séparément.

Les cinq catégories sont représentables. La démonstration utilise la mémoire de travail récente, les épisodes et les notes sémantiques. Les catégories procédurale et prospective ne disposent pas encore d’agents spécialisés.

## Alternatives et évaluation

| Solution étudiée | Décision |
| --- | --- |
| [Graphiti](https://github.com/getzep/graphiti) | Utile pour les relations temporelles complexes. Reporter la base de graphe et les services supplémentaires jusqu’à mesure du besoin. |
| [Mem0](https://github.com/mem0ai/mem0) | La couche de mémoire automatisée recouvre une partie de la gestion des révisions. Conserver une seule source de vérité pendant la mesure initiale. |
| [Letta](https://github.com/letta-ai/letta) | Sa gestion d’agents persistants recoupe l’orchestration centrale. Aucun second runtime ajouté. |
| [multilingual-e5-small](https://huggingface.co/intfloat/multilingual-e5-small) | Candidat de recherche sémantique multilingue. Comparer les requêtes françaises et les paraphrases avec les préfixes recommandés avant adoption. Aucun téléchargement. |

Les tests locaux reprennent des dimensions de [LongMemEval](https://github.com/xiaowu0162/LongMemEval), dont la temporalité et les corrections. Ils n’exécutent pas ce benchmark. Mesurer ensuite le rappel à six résultats et les faux rappels sur un corpus français avec cas sans réponse. N’ajouter les embeddings qu’avec un gain mesuré à budget de contexte constant.

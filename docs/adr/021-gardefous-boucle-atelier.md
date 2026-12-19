# 021 — Garde-fous de boucle de l’Atelier

## Contexte

Une tâche réelle de NemoChonk IQ3_XXS a enchaîné 21 générations sans aucune écriture : sur-exploration, lectures complètes répétées, 105 restaurations dont 80 dans une seule génération, puis deux compressions et un échec de format. Le détecteur existant ne comparait que des signatures d’appels strictement identiques et le plafond global de 8 générations avait été retiré par l’ADR 011.

## Décision

Un tour désigne une génération du modèle et les appels d’outils qu’elle demande. L’Atelier applique désormais des garde-fous de tour et de boucle, sans plafond global d’étapes ni règle « aucun progrès après N tours sans écriture », qui couperaient des tâches longues légitimes.

Côté agent (`ToolLoopAgent`), une politique facultative, fournie par l’Atelier :

- plafonne `restore_read` à 16 appels exécutés par tour ; les appels en excès ne sont pas exécutés et reçoivent un refus JSON explicite ;
- plafonne à 65 536 caractères le volume cumulé de résultats de lecture renvoyé au modèle par tour ; dès qu’une lecture a été renvoyée dans le tour, une lecture qui ferait dépasser le plafond est remplacée par un refus qui oriente vers `read_lines` ou `search_code`. La première lecture d’un tour reste autorisée même si elle dépasse à elle seule le plafond ;
- ne renvoie pas deux fois le même contenu de restauration d’au moins 512 caractères encore présent dans le contexte : la seconde réponse indique l’appel précédent. Après compression, le contenu disparu peut être restauré à nouveau.

Côté hôte Rust (`workshop/recovery.rs`), le détecteur de boucle complète la répétition de signatures exactes par :

- une rafale d’échecs consécutifs (seuil 8) ;
- des relectures répétées d’un même chemin dans les 24 dernières lectures (seuil 4), `read_lines` étant distingué par sa ligne de départ et `restore_read` rattaché à son chemin d’archive ; une écriture ou suppression réussie réinitialise ce suivi.

Chaque détection avertit puis s’arrête proprement après trois avertissements, en conservant le brouillon. Les compteurs sont enregistrés dans le brouillon et conservés lors d’une reprise de la même demande ; une nouvelle demande les réinitialise. Les champs ajoutés tolèrent les sauvegardes antérieures absentes.

## Conséquences

Les tests unitaires TS et Rust couvrent les plafonds, la déduplication, les rafales d’échecs, les relectures répétées, la reprise et la non-régression des tâches progressant par écritures successives. Aucun modèle supplémentaire ni téléchargement n’est requis.

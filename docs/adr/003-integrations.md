# ADR 003 — Adaptateurs locaux et portée des permissions

Décision retenue pour la phase 1.

La [décision 005](005-llama-local.md) ajoute le lancement explicite de llama.cpp et les réponses en continu. Le mode de connexion à un serveur existant est conservé.

## Inférence

Le fournisseur conversationnel utilise `POST /v1/chat/completions` avec une requête texte non diffusée en continu. L’API [llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md), son [implémentation serveur](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/server-context.cpp) et les [types du client OpenAI](https://github.com/openai/openai-node/blob/main/src/resources/chat/completions/completions.ts) ont servi de références. L’identifiant et la fenêtre sont fournis par configuration. La disponibilité réelle d’un modèle dépend du serveur de l’utilisateur. Le registre ne télécharge et ne charge rien.

## Programmation

Les [routes serveur OpenCode V1](https://github.com/anomalyco/opencode/blob/dev/services/site/src/docs/v1/content/server.mdx), le [schéma des sessions](https://github.com/anomalyco/opencode/blob/dev/packages/schema/src/v1/session.ts) et les [permissions de l’agent Plan](https://github.com/anomalyco/opencode/blob/dev/services/site/src/docs/v1/content/agents.mdx) définissent la cible de l’adaptateur.

La [nouvelle API](https://opencode.ai/docs/build/api) possède un protocole différent où l’envoi du prompt met le travail en file. Les [gestionnaires actuels](https://github.com/anomalyco/opencode/blob/dev/packages/server/src/handlers/session.ts) ne sont pas interchangeables avec V1. Pour cette étape, le client HTTP V1 direct permet une attente asynchrone du résultat et une annulation explicite sans dépendre d’un SDK absent du cache. Aucun changement de version n’est tenté après l’envoi d’une commande.

- Une commande de l’utilisateur sélectionne l’agent. Aucun souvenir ni modèle ne peut déclencher une délégation de code par lui-même.
- Le serveur doit confirmer la liste exacte des règles demandées pour une nouvelle session. Refus par défaut, lecture et recherche explicitement permises, exclusion des fichiers correspondant au motif `*.env*`. Le choix de l’agent Plan seul serait insuffisant pour restreindre le terminal.
- Le contexte est transmis après cette vérification. La CLI suit les étapes locales et conserve l’identifiant de la session distante. Elle récupère les parties texte de la réponse sans recopier le raisonnement. La fermeture de la connexion est complétée par un appel à la route d’arrêt avec son propre délai.
- Ce mécanisme repose sur un serveur local de confiance. Il ne garantit aucune isolation du processus tiers. Un écho de permissions ne prouve pas leur exécution. La CLI ne couvre pas les réglages réseau du serveur, ses journaux ni sa politique de conservation.

L’intégration réelle devra être qualifiée dans un dépôt jetable avec un OpenCode V1 compatible, un modèle local et un test négatif d’écriture. Le SDK de la version cible pourra alors être évalué derrière le contrat CodingEngine. Les événements détaillés, les relances dans la même session et l’approbation interactive des modifications restent ouverts.

## Voix

La boucle de [katipally/OpenLive](https://github.com/katipally/openlive) illustre la cascade détection de parole, transcription, modèle puis synthèse avec interruption. [byte271/Openlive](https://github.com/byte271/Openlive) illustre la séparation des contraintes de temps réel et du raisonnement. Retenir deux contrats distincts pour une future cascade et la conversation native duplex. Aucun modèle vocal ou visuel n’est qualifié ici. Ne déduire aucune capacité d’appel d’outil ou d’injection de contexte d’une simple prise en charge du duplex.

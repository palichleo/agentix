# 011 — Boucle d’outils de l’agent local

Décision retenue pour la phase 1.

Le fournisseur conversationnel et l’agent gagnent la capacité d’appeler des outils en local. Le
protocole `POST /v1/chat/completions` et le gabarit jinja du préréglage `qwen4-opencode`
fournissent les appels d’outils natifs ; aucune bibliothèque externe n’est ajoutée.

## Contrat

- `Execution.confirm` décrit la politique de l’hôte pour chaque permission d’outil. Sans
  politique explicite, seul un outil de lecture s’exécute automatiquement. L’orchestrateur
  journalise un `PermissionRequested` avant chaque consultation de la politique.
- `StepProvider.step` envoie la liste des outils et relaie les `tool_calls` et les résultats
  sans les interpréter. `LocalChatProvider` traduit les messages `tool` du protocole OpenAI.
- `ToolLoopAgent` conduit la boucle : génération, exécution des outils confirmés, renvoi des
  résultats sous `role: "tool"`, puis réponse finale. Chaque résultat est limité à 1 Mio.

## Révision du 18 décembre 2026

Le plafond initial de huit générations évitait une boucle sans fin. Deux demandes réelles
ont épuisé ces tours pendant la recherche des sources, avant la première écriture.
Le compteur sert désormais uniquement à journaliser la progression. La boucle continue
jusqu’à la réponse finale, une annulation ou une erreur. Aucune pause périodique
n’est imposée. Les permissions de chaque outil et la validation de la copie restent en vigueur.

## Limites

- Le résultat d’un outil, une erreur ou un refus de permission revient au modèle comme donnée.
  Un refus ne casse jamais la tâche.
- Le moteur Rust ne décide rien des outils : il journalise la demande de permission, l’hôte
  (CLI ou pont bureau) décide.
- La capacité `tools` d’un modèle reste déclarative dans le registre ; le préréglage
  `qwen4-opencode` l’active, les autres profils locaux restent sans outils.

## Vérification de l’étape 1

L’[étape 2](013-atelier.md) intègre ensuite les outils d’édition au bureau, uniquement lors d’une demande explicite dans l’atelier.

Le dialogue du bureau et de la CLI passe encore par `ConversationAgent`. Aucun outil de
lecture de fichier ou d’écriture n’est installé. La boucle est vérifiée par injection.
L’orchestrateur journalise aussi la politique par défaut. Une annulation reçue pendant
la confirmation empêche le démarrage de l’outil. Les identifiants d’appel doivent être uniques
dans chaque réponse. La limite de
1 Mio inclut le marqueur de troncature et respecte les caractères UTF-8. Les messages
d’exception internes ne sont pas transmis au modèle.

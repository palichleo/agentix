# 022 — Appels d’outils malformés récupérables

## Contexte

Lors de l’échec NemoChonk IQ3_XXS, des fragments d’outils mal formés ont fait échouer `mergeCalls` (« Index d’outil invalide ») et donc toute la tâche. D’autres anomalies de format (arguments non JSON, identifiants dupliqués, fragments contradictoires) étaient également fatales alors qu’elles relèvent de la sortie du modèle, pas de l’infrastructure.

## Décision

L’assemblage des fragments de flux dans `packages/inference/src/chat.ts` indexe les appels par leur `index` au lieu d’exiger des indices contigus dans l’ordre d’arrivée. Les indices hors ordre ou espacés sont donc acceptés puis triés, dans la limite de 128 appels ; un fragment qui contredit un appel déjà reçu au même indice reste refusé.

Les erreurs imputables au format de sortie du modèle (index invalide, fragment ou appel invalide, identifiant dupliqué, fin d’outil sans détail, réponse vide) portent le nom `MalformedToolCall`. Les erreurs d’infrastructure, de troncature de tokens ou de serveur gardent leur traitement strict et ne sont pas retentées.

`ToolLoopAgent` intercepte `MalformedToolCall` : il ajoute au contexte un message d’erreur court demandant un appel complet et valide, puis relance la génération, au plus deux fois (trois tentatives). Au-delà, la tâche échoue avec un message explicite (« Format d’appel d’outil invalide après 3 tentatives »). Aucun outil n’est exécuté pour une génération malformée, et le brouillon reste conservé.

## Conséquences

Un modèle qui dérape ponctuellement peut se corriger sans perdre la tâche. Les tests couvrent l’assemblage hors ordre, le nom récupérable des erreurs, la relance avec rappel, l’échec après trois tentatives et l’absence de relance pour les erreurs non concernées.

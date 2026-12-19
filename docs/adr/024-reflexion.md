# 024 — Budget de réflexion par génération

## Constat

Le gabarit du GGUF NemoChonk installé utilise `reasoning_effort`, avec `high` par défaut. Il ignore `enable_thinking`. Le serveur lancé avec `--reasoning off` pouvait donc encore produire du raisonnement pendant toute la fenêtre de sortie. Une tâche interrompue a passé 266 secondes dans huit générations et 55 lectures ou recherches. La dernière génération a produit uniquement du raisonnement. La fenêtre de contexte et la limite de génération sont distinctes.

## Décision

Le bureau et la CLI transmettent un mode explicite hors du texte utilisateur. Rust calcule le budget une fois par tâche si le modèle déclare la capacité de réflexion. Le plafond Ultra vaut la moitié de la sortie du profil, au plus 2 048 tokens. High en prend la moitié, Médium un huitième et Instantané zéro. Chaque génération, y compris après compression ou correction du format, reprend ce budget. Une génération peut se terminer plus tôt.

| Mode | NemoChonk et Qwen 35B | Profil avec 1 024 tokens de sortie | Effort NemoChonk | Rappel après lectures |
|---|---:|---:|---|---:|
| Instantané | 0 | 0 | low | 8 |
| Médium, par défaut | 256 | 64 | low | 16 |
| High | 1 024 | 256 | high | 32 |
| Ultra | 2 048 | 512 | max | 48 |

L’adaptateur applique [les options de chat de llama.cpp](https://github.com/ggml-org/llama.cpp/blob/b13465/tools/server/README.md#post-v1chatcompletions-openai-compatible-chat-completions-api) et [le budget par requête de b13465](https://github.com/ggml-org/llama.cpp/blob/b13465/tools/server/server-common.cpp#L1591-L1632). Il envoie `reasoning_budget_tokens` et, pour NemoChonk, l’effort accepté par son gabarit. Les autres profils locaux reçoivent `chat_template_kwargs.enable_thinking`. Le plafond dépend de la reconnaissance des balises de réflexion par llama.cpp. Les gabarits personnalisés peuvent ignorer ces réglages. La simulation, Haru et les services externes restent inchangés.

En Atelier, chaque intervalle de lectures ou recherches réussies sans écriture déclenche un rappel dans le résultat de l’outil. Le modèle doit agir si les informations suffisent, répondre ou cibler le point manquant. Une écriture réussie réinitialise le compteur. Le rappel ne donne aucune autorisation et ne force aucune écriture. Les [protections de boucle](021-gardefous-boucle-atelier.md) restent actives. Les réponses tronquées échouent avec le motif `OutputLimit` et les appels partiels restent inexécutés.

Le compteur vaut zéro à la lecture des anciennes sauvegardes. Une reprise utilise le mode choisi dans la fenêtre. Si les sources ont changé et qu’une demande interrompue ne contenait aucune modification, l’Atelier conserve la demande, la session et l’image éventuelle. Il renouvelle la révision et oublie le contexte de travail périmé. Le journal de la discussion reste consultable. La présence d’une modification dans le brouillon maintient le refus de reprise sur une base différente.

## Vérification

Les tests hors ligne vérifient les options HTTP, les budgets des petits profils, la reprise et la non-exécution des sorties tronquées. Sur le NemoChonk local, un même calcul a produit 5, 44, 86 et 132 tokens de sortie selon le mode. Les quatre réponses étaient correctes sur cet essai. Un appel de lecture synthétique en Instantané n’a généré aucun fragment de réflexion. Les mesures dépendent de la demande et du chargement du modèle.

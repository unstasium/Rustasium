# Publier ce dépôt sur GitHub (privé)

Le dépôt local est prêt : le checkpoint complet est committé sur `main`.

## 1. Authentifier GitHub CLI (une seule fois)

```bash
gh auth login
```

Choisir :
- **GitHub.com**
- **HTTPS**
- **Login with a web browser** (ou coller un token avec le scope `repo`)

## 2. Créer le dépôt privé et pousser

```bash
scripts/publish_private_github.sh
```

Le script :
1. vérifie `gh auth status` ;
2. crée un dépôt **privé** portant le nom du dossier (`Minecraft_Rust`) ;
3. ajoute `origin` et pousse `main`.

Pour choisir un autre nom :

```bash
scripts/publish_private_github.sh mon-nom-de-depot
```

## 3. Vérifier

```bash
gh repo view --web
```

## Notes

- `test_worlds/`, `mcp_reborn/`, `target/` et les sons Vanilla sont
  **gitignored** : ils ne sont pas poussés (données volumineuses ou
  utilisateur).
- Le dépôt contient le client Rust, `tools/mc-anvil`, les docs (`docs/`) et
  les tests.
- Si tu préfères un dépôt existant :
  ```bash
  git remote add origin git@github.com:<toi>/<depot>.git
  git push -u origin main
  ```

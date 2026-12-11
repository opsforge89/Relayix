ALTER TABLE routes DROP CONSTRAINT routes_source_kind_check;
ALTER TABLE routes ADD CONSTRAINT routes_source_kind_check
    CHECK (source_kind IN ('generic', 'github', 'gitlab'));
ALTER TABLE routes ADD COLUMN gitlab_config JSONB NOT NULL DEFAULT '{}'::jsonb;
ALTER TABLE routes ADD COLUMN gitlab_secrets_encrypted BOOLEAN NOT NULL DEFAULT FALSE;
CREATE FUNCTION enforce_gitlab_secret_mode() RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.gitlab_config ? 'webhook_secret' OR NEW.gitlab_config ? 'signing_token' THEN
  IF NOT NEW.gitlab_secrets_encrypted AND EXISTS(SELECT 1 FROM secrets_state) THEN
   RAISE EXCEPTION 'GitLab webhook secrets must be encrypted' USING ERRCODE='23514';
  END IF;
  IF NEW.gitlab_secrets_encrypted AND (
   (NEW.gitlab_config ? 'webhook_secret' AND (NEW.gitlab_config->>'webhook_secret') NOT LIKE 'v1:%') OR
   (NEW.gitlab_config ? 'signing_token' AND (NEW.gitlab_config->>'signing_token') NOT LIKE 'v1:%')
  ) THEN
   RAISE EXCEPTION 'Encrypted GitLab webhook secret format required' USING ERRCODE='23514';
  END IF;
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER routes_gitlab_secret_mode BEFORE INSERT OR UPDATE ON routes
 FOR EACH ROW EXECUTE FUNCTION enforce_gitlab_secret_mode();

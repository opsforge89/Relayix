ALTER TABLE routes ADD COLUMN source_kind TEXT NOT NULL DEFAULT 'generic'
    CHECK (source_kind IN ('generic', 'github'));
ALTER TABLE routes ADD COLUMN recipient_rules JSONB NOT NULL DEFAULT '{}'::jsonb;
ALTER TABLE routes ADD COLUMN github_config JSONB NOT NULL DEFAULT '{}'::jsonb;
ALTER TABLE routes ADD COLUMN github_secrets_encrypted BOOLEAN NOT NULL DEFAULT FALSE;
CREATE FUNCTION enforce_github_secret_mode() RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.github_config ? 'webhook_secret' THEN
  IF NOT NEW.github_secrets_encrypted AND EXISTS(SELECT 1 FROM secrets_state) THEN
   RAISE EXCEPTION 'GitHub webhook secret must be encrypted' USING ERRCODE='23514';
  END IF;
  IF NEW.github_secrets_encrypted AND (NEW.github_config->>'webhook_secret') NOT LIKE 'v1:%' THEN
   RAISE EXCEPTION 'Encrypted GitHub webhook secret format required' USING ERRCODE='23514';
  END IF;
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER routes_github_secret_mode BEFORE INSERT OR UPDATE ON routes
 FOR EACH ROW EXECUTE FUNCTION enforce_github_secret_mode();

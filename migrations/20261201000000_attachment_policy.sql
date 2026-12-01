ALTER TABLE attachment_storage
 ADD COLUMN enabled BOOLEAN NOT NULL DEFAULT TRUE,
 ADD COLUMN retain_history BOOLEAN NOT NULL DEFAULT TRUE;

ALTER TABLE event_attachments
 ADD COLUMN size_bytes INT,
 ADD COLUMN purged_at TIMESTAMPTZ;
UPDATE event_attachments SET size_bytes=octet_length(data);
ALTER TABLE event_attachments ALTER COLUMN size_bytes SET NOT NULL;
ALTER TABLE event_attachments ADD CHECK(size_bytes BETWEEN 0 AND 10485760);

CREATE OR REPLACE FUNCTION account_attachment_storage() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE charge BIGINT;
BEGIN
 IF TG_OP='INSERT' THEN
  NEW.size_bytes := octet_length(NEW.data);
  charge := GREATEST(octet_length(NEW.data),4096);
 ELSIF TG_OP='UPDATE' THEN
  NEW.size_bytes := OLD.size_bytes;
  IF NEW.purged_at IS NOT NULL THEN NEW.data := ''::bytea; END IF;
  charge := GREATEST(octet_length(NEW.data),4096)-GREATEST(octet_length(OLD.data),4096);
 ELSE
  charge := -GREATEST(octet_length(OLD.data),4096);
 END IF;
 UPDATE attachment_storage SET bytes_used=bytes_used+charge
  WHERE singleton AND (charge<=0 OR bytes_used+charge<=limit_bytes);
 IF NOT FOUND THEN RAISE EXCEPTION 'Attachment storage budget exceeded' USING ERRCODE='P0001'; END IF;
 IF TG_OP='DELETE' THEN RETURN OLD; END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER attachment_storage_update BEFORE UPDATE ON event_attachments
 FOR EACH ROW EXECUTE FUNCTION account_attachment_storage();
CREATE INDEX event_attachments_retained ON event_attachments(event_id) WHERE purged_at IS NULL;

-- Retry admission and blob cleanup serialize on the same group leader. Pending
-- work already prevents cleanup, so ordinary claims and lease renewals need no lock.
CREATE FUNCTION require_retained_attachments() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE leader UUID;
BEGIN
 IF NEW.status NOT IN ('queued','processing') THEN RETURN NEW; END IF;
 IF TG_OP='UPDATE' THEN
  IF OLD.status IN ('queued','processing') THEN RETURN NEW; END IF;
 END IF;
 SELECT COALESCE(g.leader_event_id,e.id) INTO leader FROM events e
  LEFT JOIN event_groups g ON g.id=e.group_id WHERE e.id=NEW.event_id;
 PERFORM pg_advisory_xact_lock(hashtextextended('attachments:'||leader::text,0));
 IF EXISTS(SELECT 1 FROM event_attachments WHERE event_id=NEW.event_id AND purged_at IS NOT NULL) THEN
  RAISE EXCEPTION 'Attachment contents are no longer retained' USING ERRCODE='P0002';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER delivery_retained_attachments BEFORE INSERT OR UPDATE OF status ON deliveries
 FOR EACH ROW EXECUTE FUNCTION require_retained_attachments();

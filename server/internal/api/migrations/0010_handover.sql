-- A device can hand itself over to a new key: the Windows app, when the system service takes
-- over the PC it added. The code for that is made by the device, not by a person, and says
-- which device the new one replaces.
ALTER TABLE enrollment_tokens ALTER COLUMN issued_by DROP NOT NULL;
ALTER TABLE enrollment_tokens ADD COLUMN replaces_device_id uuid REFERENCES devices(id) ON DELETE CASCADE;

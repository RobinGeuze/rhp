<?php

declare(strict_types=1);

namespace DoctrineMigrations;

use Doctrine\DBAL\Schema\Schema;
use Doctrine\Migrations\AbstractMigration;

/**
 * Auto-generated Migration: Please modify to your needs!
 */
final class Version20260101000000 extends AbstractMigration
{
    public function getDescription(): string
    {
        return '';
    }

    public function up(Schema $schema): void
    {
        // this up() migration is auto-generated, please modify it to your needs
        $this->addSql('CREATE TABLE article (id INT AUTO_INCREMENT NOT NULL, title VARCHAR(120) NOT NULL, body LONGTEXT DEFAULT NULL, meta JSON NOT NULL, price NUMERIC(12, 4) NOT NULL, ratio DOUBLE PRECISION NOT NULL, live TINYINT NOT NULL, big BIGINT UNSIGNED NOT NULL, at DATETIME NOT NULL, data LONGBLOB DEFAULT NULL, kind VARCHAR(10) NOT NULL, version INT DEFAULT 1 NOT NULL, UNIQUE INDEX UNIQ_23A0E662B36786B (title), INDEX IDX_23A0E663BC4BCD96A57FD3C (kind, at), PRIMARY KEY (id)) DEFAULT CHARACTER SET utf8mb4');
        $this->addSql('CREATE TABLE article_tag (article_id INT NOT NULL, tag_name VARCHAR(20) NOT NULL, INDEX IDX_919694F97294869C (article_id), INDEX IDX_919694F9B02CC1B0 (tag_name), PRIMARY KEY (article_id, tag_name)) DEFAULT CHARACTER SET utf8mb4');
        $this->addSql('CREATE TABLE remark (id INT AUTO_INCREMENT NOT NULL, text VARCHAR(200) NOT NULL, article_id INT NOT NULL, INDEX IDX_E1CAD8397294869C (article_id), PRIMARY KEY (id)) DEFAULT CHARACTER SET utf8mb4');
        $this->addSql('CREATE TABLE tag (name VARCHAR(20) NOT NULL, PRIMARY KEY (name)) DEFAULT CHARACTER SET utf8mb4');
        $this->addSql('CREATE TABLE messenger_messages (id BIGINT AUTO_INCREMENT NOT NULL, body LONGTEXT NOT NULL, headers LONGTEXT NOT NULL, queue_name VARCHAR(190) NOT NULL, created_at DATETIME NOT NULL, available_at DATETIME NOT NULL, delivered_at DATETIME DEFAULT NULL, INDEX IDX_75EA56E0FB7336F0E3BD61CE16BA31DBBF396750 (queue_name, available_at, delivered_at, id), PRIMARY KEY (id))');
        $this->addSql('ALTER TABLE article_tag ADD CONSTRAINT FK_919694F97294869C FOREIGN KEY (article_id) REFERENCES article (id) ON DELETE CASCADE');
        $this->addSql('ALTER TABLE article_tag ADD CONSTRAINT FK_919694F9B02CC1B0 FOREIGN KEY (tag_name) REFERENCES tag (name)');
        $this->addSql('ALTER TABLE remark ADD CONSTRAINT FK_E1CAD8397294869C FOREIGN KEY (article_id) REFERENCES article (id)');
    }

    public function down(Schema $schema): void
    {
        // this down() migration is auto-generated, please modify it to your needs
        $this->addSql('ALTER TABLE article_tag DROP FOREIGN KEY FK_919694F97294869C');
        $this->addSql('ALTER TABLE article_tag DROP FOREIGN KEY FK_919694F9B02CC1B0');
        $this->addSql('ALTER TABLE remark DROP FOREIGN KEY FK_E1CAD8397294869C');
        $this->addSql('DROP TABLE article');
        $this->addSql('DROP TABLE article_tag');
        $this->addSql('DROP TABLE remark');
        $this->addSql('DROP TABLE tag');
        $this->addSql('DROP TABLE messenger_messages');
    }
}
